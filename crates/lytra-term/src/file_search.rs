//! The search view of the sidebar: a text box and the lines found in the
//! folder's files, grouped by file. `find_files.rs` does the searching.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use lytra_ui_core::Rect;
use lytra_ui_render::{FontKind, Painter, TextStyle};
use lytra_ui_text::editor::Editor;
use lytra_ui_theme::Theme;
use lytra_ui_widgets::icons;
use lytra_ui_widgets::ime::Caret;
use lytra_ui_widgets::text_field;
use lytra_ui_widgets::tooltip::Tip;

use crate::find_files::{self, Batch, FoundFile, MAX_LINES, Options};

/// Sizes in logical pixels.
const PAD: f32 = 8.0;
/// The "Search" over the box.
const LABEL_HEIGHT: f32 = 24.0;
const BOX_HEIGHT: f32 = 32.0;
/// A button inside the box.
const TOGGLE: f32 = 24.0;
const STATUS_HEIGHT: f32 = 26.0;
const ROW_HEIGHT: f32 = 22.0;
const FONT_SIZE: f32 = 12.5;
/// Shorter texts are in every file.
const MIN_QUERY: usize = 2;
/// A search waits this long for the next key before it starts.
const TYPING_PAUSE: Duration = Duration::from_millis(150);

/// What is under the pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    Query,
    /// The button "Aa": capital letters count.
    Case,
    /// The button ".*": the text is a regular expression.
    Regex,
    Row(usize),
}

/// A line of the list: the folder, a file, or a line found in it (indices
/// into the files found and their lines).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    Root,
    File(usize),
    Line(usize, usize),
}

/// Where a result is, to open it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub path: PathBuf,
    pub line: usize,
    pub range: std::ops::Range<usize>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum State {
    /// Nothing to search.
    #[default]
    Idle,
    Running,
    Done,
    /// Not a valid regular expression.
    Invalid,
}

#[derive(Debug, Default)]
pub struct FileSearch {
    pub query: Editor,
    /// The text box has the keyboard.
    pub focused: bool,
    options: Options,
    state: State,
    files: Vec<FoundFile>,
    /// The files shown are from the previous search, until this one finds.
    outdated: bool,
    /// Files whose lines are folded away.
    closed: HashSet<PathBuf>,
    root_closed: bool,
    rows: Vec<Row>,
    selected: Option<usize>,
    hover: Option<Hit>,
    scroll: usize,
    /// The search whose results count; threads of older ones stop.
    latest: Arc<AtomicU64>,
}

impl FileSearch {
    /// Searches `root` for the text in the box, on its own thread; `send`
    /// brings the results to [`FileSearch::receive`].
    pub fn start(&mut self, root: PathBuf, send: impl Fn(Batch) + Send + 'static) {
        let id = self.latest.fetch_add(1, Ordering::Relaxed) + 1;
        let query = self.query.text().to_owned();
        if query.trim().chars().count() < MIN_QUERY {
            self.state = State::Idle;
            self.clear();
            return;
        }
        let Some(pattern) = find_files::pattern(&query, self.options) else {
            self.state = State::Invalid;
            self.clear();
            return;
        };
        self.state = State::Running;
        self.outdated = true;
        let latest = Arc::clone(&self.latest);
        let started = std::thread::Builder::new().name("find-files".into()).spawn(move || {
            std::thread::sleep(TYPING_PAUSE);
            let cancelled = || latest.load(Ordering::Relaxed) != id;
            if !cancelled() {
                find_files::search(id, &root, &pattern, cancelled, send);
            }
        });
        if let Err(err) = started {
            log::warn!("could not search the files: {err}");
            self.state = State::Done;
        }
    }

    /// Takes the results of a search, unless a newer one started.
    pub fn receive(&mut self, batch: Batch) {
        if batch.id != self.latest.load(Ordering::Relaxed) {
            return;
        }
        if self.outdated {
            self.clear();
        }
        self.files.extend(batch.files);
        if batch.done {
            self.state = State::Done;
        }
        self.list_rows();
    }

    fn clear(&mut self) {
        self.outdated = false;
        self.files.clear();
        self.closed.clear();
        self.root_closed = false;
        self.selected = None;
        self.scroll = 0;
        self.list_rows();
    }

    fn list_rows(&mut self) {
        self.rows.clear();
        if !self.files.is_empty() {
            self.rows.push(Row::Root);
        }
        for (i, file) in self.files.iter().enumerate().filter(|_| !self.root_closed) {
            self.rows.push(Row::File(i));
            if !self.closed.contains(&file.path) {
                self.rows.extend((0..file.lines.len()).map(|j| Row::Line(i, j)));
            }
        }
        self.scroll = self.scroll.min(self.rows.len().saturating_sub(1));
        self.hover = None;
    }

    /// Turns "Aa" or ".*" on or off; the search has to start again.
    pub fn toggle(&mut self, button: Hit) {
        match button {
            Hit::Case => self.options.case = !self.options.case,
            Hit::Regex => self.options.regex = !self.options.regex,
            Hit::Query | Hit::Row(_) => {}
        }
    }

    /// How many lines were found.
    fn total(&self) -> usize {
        self.files.iter().map(|file| file.lines.len()).sum()
    }

    /// A click on row `index`: a file folds or unfolds, a line is opened.
    pub fn click(&mut self, index: usize) -> Option<Target> {
        let row = *self.rows.get(index)?;
        self.selected = Some(index);
        match row {
            Row::Root => {
                self.root_closed = !self.root_closed;
                self.list_rows();
                None
            }
            Row::File(i) => {
                let path = self.files[i].path.clone();
                if !self.closed.remove(&path) {
                    self.closed.insert(path);
                }
                self.list_rows();
                None
            }
            Row::Line(i, j) => {
                let (file, line) = (&self.files[i], &self.files[i].lines[j]);
                Some(Target { path: file.path.clone(), line: line.line, range: line.range.clone() })
            }
        }
    }

    /// Enter: opens the selected line, or the first one found.
    pub fn open_selected(&mut self) -> Option<Target> {
        let is_line = |row: &Row| matches!(row, Row::Line(..));
        let index = self
            .selected
            .filter(|&i| self.rows.get(i).is_some_and(is_line))
            .or_else(|| self.rows.iter().position(is_line))?;
        self.click(index)
    }

    /// Selects the next line found, down or up, and keeps it in view.
    pub fn step(&mut self, down: bool, area: Rect, scale: f32) {
        let is_line = |i: &usize| matches!(self.rows.get(*i), Some(Row::Line(..)));
        let next = match (self.selected, down) {
            (None, _) => (0..self.rows.len()).find(is_line),
            (Some(at), true) => (at + 1..self.rows.len()).find(is_line),
            (Some(at), false) => (0..at).rev().find(is_line),
        };
        let Some(next) = next else { return };
        self.selected = Some(next);
        let visible = visible_rows(area, scale);
        if next < self.scroll {
            // With its file's name above when it is the first one.
            self.scroll = next.saturating_sub(1);
        } else if next >= self.scroll + visible {
            self.scroll = next + 1 - visible;
        }
    }

    /// Moves the list by `lines` (positive: up).
    pub fn scroll(&mut self, lines: i32, area: Rect, scale: f32) {
        let max = self.rows.len().saturating_sub(visible_rows(area, scale));
        let next = self.scroll as i64 - i64::from(lines);
        self.scroll = next.clamp(0, max as i64) as usize;
    }

    /// What is at `(x, y)` when the view fills `area`.
    pub fn hit(&self, area: Rect, scale: f32, x: f32, y: f32) -> Option<Hit> {
        if !area.contains(x, y) {
            return None;
        }
        let query = query_box(area, scale);
        if query.contains(x, y) {
            let button = [Hit::Case, Hit::Regex]
                .into_iter()
                .find(|&b| toggle_rect(b, query, scale).contains(x, y));
            return Some(button.unwrap_or(Hit::Query));
        }
        let top = list_top(area, scale);
        if y < top {
            return None;
        }
        let index = self.scroll + ((y - top) / (ROW_HEIGHT * scale).round()) as usize;
        (index < self.rows.len()).then_some(Hit::Row(index))
    }

    /// What the button under the pointer does; the view fills `area`.
    pub fn tip(&self, area: Rect, scale: f32) -> Option<Tip> {
        let button = self.hover?;
        let label = match button {
            Hit::Case => "Match case",
            Hit::Regex => "Use regular expression",
            Hit::Query | Hit::Row(_) => return None,
        };
        Some(Tip::new(toggle_rect(button, query_box(area, scale), scale), label, None))
    }

    /// Sets what is under the pointer. Returns whether it changed.
    pub fn set_hover(&mut self, hit: Option<Hit>) -> bool {
        let changed = self.hover != hit;
        self.hover = hit;
        changed
    }

    /// The line under the box: how many results there are.
    fn status(&self) -> String {
        let lines = self.total();
        let plural = |n: usize| if n == 1 { "" } else { "s" };
        match self.state {
            State::Idle => String::new(),
            State::Invalid => "Not a valid expression".to_owned(),
            State::Running if self.outdated || lines == 0 => "Searching…".to_owned(),
            State::Done if lines == 0 => "No results".to_owned(),
            _ => {
                let more = if lines >= MAX_LINES { "+" } else { "" };
                let files = self.files.len();
                format!("{lines}{more} result{} in {files} file{}", plural(lines), plural(files))
            }
        }
    }

    /// Returns the cursor of the box.
    pub fn paint(
        &self,
        p: &mut Painter<'_>,
        theme: &Theme,
        area: Rect,
        scale: f32,
        root: Option<&Path>,
        cursor_visible: bool,
    ) -> Caret<'_> {
        let s = |v: f32| (v * scale).round();
        let ui = |color| TextStyle { font: FontKind::Ui, size: s(FONT_SIZE), color };
        let text_h = p.line_height(ui(theme.foreground));
        let right = area.x + area.w - s(PAD);

        let label_y = area.y + ((s(LABEL_HEIGHT) - text_h) / 2.0).round();
        p.text(area.x + s(PAD), label_y, "Search", ui(theme.muted));
        let caret = self.paint_box(p, theme, query_box(area, scale), scale, cursor_visible);

        if self.state == State::Idle {
            paint_welcome(p, theme, area, scale, root);
            return caret;
        }
        let invalid = self.state == State::Invalid;
        let small = TextStyle { size: s(11.5), ..ui(theme.muted) };
        let status_y = list_top(area, scale) - s(STATUS_HEIGHT);
        let y = status_y + ((s(STATUS_HEIGHT) - p.line_height(small)) / 2.0).round();
        let x = area.x + s(PAD + 2.0);
        p.text_clipped(
            x,
            y,
            &self.status(),
            TextStyle { color: if invalid { theme.danger } else { theme.muted }, ..small },
            right - x,
        );

        let row_h = s(ROW_HEIGHT);
        let mut y = list_top(area, scale);
        for (index, row) in self.rows.iter().enumerate().skip(self.scroll) {
            if y + row_h > area.y + area.h {
                break;
            }
            let line = Rect::new(area.x + s(4.0), y, area.w - s(8.0) - 1.0, row_h);
            let behind = if self.selected == Some(index) {
                p.rounded_rect(line, s(4.0), theme.surface, 1.0);
                theme.surface
            } else if self.hover == Some(Hit::Row(index)) {
                p.rounded_rect(line, s(4.0), theme.surface, 0.5);
                theme.background.mix(theme.surface, 0.5)
            } else {
                theme.background
            };
            let text_y = y + ((row_h - text_h) / 2.0).round();
            let slot = |x: f32| Rect::new(x, y, s(16.0), row_h);
            match *row {
                Row::Root => {
                    let right = paint_count(p, theme, self.total(), line, scale);
                    let x = area.x + s(PAD);
                    icons::chevron(p, slot(x), s(14.0), !self.root_closed, theme.muted);
                    icons::folder(p, slot(x + s(16.0)), s(14.0), theme.muted, behind);
                    let x = x + s(37.0);
                    p.text_clipped(x, text_y, &folder_name(root), ui(theme.foreground), right - x);
                }
                Row::File(i) => {
                    let path = &self.files[i].path;
                    let right = paint_count(p, theme, self.files[i].lines.len(), line, scale);
                    let mut x = area.x + s(PAD + 8.0);
                    let open = !self.closed.contains(path);
                    icons::chevron(p, slot(x), s(14.0), open, theme.muted);
                    x += s(16.0);
                    icons::for_file(p, path, slot(x), s(14.0), theme.muted, behind);
                    x += s(21.0);
                    let (name, folder) = split_path(path, root);
                    x += p.text_clipped(x, text_y, &name, ui(theme.foreground), right - x);
                    x += s(6.0);
                    if x + s(24.0) < right {
                        let folder_y = y + ((row_h - p.line_height(small)) / 2.0).round();
                        p.text_clipped(x, folder_y, &folder, small, right - x);
                    }
                }
                Row::Line(i, j) => {
                    let found = &self.files[i].lines[j];
                    let (text, mark) = (&found.snippet, &found.mark);
                    // The match lit, the rest of the line muted around it.
                    let parts = [
                        (&text[..mark.start], theme.muted, false),
                        (&text[mark.clone()], theme.foreground, true),
                        (&text[mark.end..], theme.muted, false),
                    ];
                    let mut x = area.x + s(PAD + 26.0);
                    for (part, color, lit) in parts {
                        let room = right - x;
                        if part.is_empty() || room < s(8.0) {
                            continue;
                        }
                        let w = p.measure(part, ui(color)).min(room);
                        if lit {
                            let back = Rect::new(x, text_y, w, text_h);
                            p.rounded_rect(back, s(2.0), behind.mix(theme.accent, 0.4), 1.0);
                        }
                        p.text_clipped(x, text_y, part, ui(color), room);
                        x += w;
                    }
                }
            }
            y += row_h;
        }
        caret
    }

    fn paint_box(
        &self,
        p: &mut Painter<'_>,
        theme: &Theme,
        rect: Rect,
        scale: f32,
        cursor_visible: bool,
    ) -> Caret<'_> {
        let s = |v: f32| (v * scale).round();
        let line = s(1.0).max(1.0);
        let edge = if self.focused { theme.accent } else { theme.border };
        p.rounded_rect(rect, s(5.0), edge, 1.0);
        let inside =
            Rect::new(rect.x + line, rect.y + line, rect.w - 2.0 * line, rect.h - 2.0 * line);
        p.rounded_rect(inside, s(5.0) - line, theme.surface, 1.0);

        let mono = |color| TextStyle { font: FontKind::Mono, size: s(12.5), color };
        let text_h = p.line_height(mono(theme.foreground));
        let y = rect.y + ((rect.h - text_h) / 2.0).round();
        let left = rect.x + s(8.0);
        let room = (toggle_rect(Hit::Case, rect, scale).x - s(4.0) - left).max(0.0);
        if self.query.text().is_empty() {
            p.text_clipped(
                left,
                y,
                "Search in files",
                TextStyle { font: FontKind::Ui, ..mono(theme.muted) },
                room,
            );
        }
        for (button, label, on) in
            [(Hit::Case, "Aa", self.options.case), (Hit::Regex, ".*", self.options.regex)]
        {
            let spot = toggle_rect(button, rect, scale);
            let hovered = self.hover == Some(button);
            if on {
                p.rounded_rect(spot, s(4.0), theme.surface.mix(theme.accent, 0.35), 1.0);
            } else if hovered {
                p.rounded_rect(spot, s(4.0), theme.border, 1.0);
            }
            let color = if on || hovered { theme.foreground } else { theme.muted };
            let style = TextStyle { font: FontKind::UiBold, size: s(12.0), color };
            let at = spot.centered(p.measure(label, style), p.line_height(style));
            p.text(at.x.round(), at.y.round(), label, style);
        }
        let style = mono(theme.foreground);
        let x = text_field::paint(p, &self.query, [left, y], room, style);
        if self.focused && cursor_visible {
            p.rect(x.round(), y, s(2.0).max(2.0), text_h, theme.accent);
        }
        Caret {
            x,
            y,
            h: text_h,
            left,
            right: left + room,
            style,
            background: theme.surface,
            column: None,
            after: Some(self.query.after_cursor()),
        }
    }
}

fn query_box(area: Rect, scale: f32) -> Rect {
    let s = |v: f32| (v * scale).round();
    Rect::new(area.x + s(PAD), area.y + s(LABEL_HEIGHT), area.w - 2.0 * s(PAD), s(BOX_HEIGHT))
}

/// Where the button `Hit::Case` or `Hit::Regex` is in the box.
fn toggle_rect(button: Hit, query: Rect, scale: f32) -> Rect {
    let s = |v: f32| (v * scale).round();
    let from_right = if button == Hit::Regex { 1.0 } else { 2.0 };
    let x = query.x + query.w - s(4.0) - from_right * s(TOGGLE) - (from_right - 1.0) * s(2.0);
    Rect::new(x, query.y + ((query.h - s(TOGGLE)) / 2.0).round(), s(TOGGLE), s(TOGGLE))
}

/// A number in a pill at the right of `row`; returns where the text on its
/// left has to end.
fn paint_count(p: &mut Painter<'_>, theme: &Theme, count: usize, row: Rect, scale: f32) -> f32 {
    let s = |v: f32| (v * scale).round();
    let text = count.to_string();
    let style = TextStyle { font: FontKind::UiBold, size: s(11.0), color: theme.background };
    let text_w = p.measure(&text, style).ceil();
    let (w, h) = ((text_w + s(10.0)).max(s(18.0)), s(16.0));
    let x = row.x + row.w - s(4.0) - w;
    let pill = Rect::new(x, row.y + ((row.h - h) / 2.0).round(), w, h);
    p.rounded_rect(pill, s(5.0), theme.accent, 1.0);
    let at = pill.centered(text_w, p.line_height(style));
    p.text(at.x.round(), at.y.round(), &text, style);
    x - s(6.0)
}

/// What the empty view says, in the middle.
fn paint_welcome(p: &mut Painter<'_>, theme: &Theme, area: Rect, scale: f32, root: Option<&Path>) {
    let s = |v: f32| (v * scale).round();
    let title = TextStyle { font: FontKind::UiBold, size: s(13.0), color: theme.muted };
    let body = TextStyle { font: FontKind::Ui, size: s(FONT_SIZE), color: theme.muted };
    let hint = format!("Find any text inside the files of {}", folder_name(root));
    let lines = wrap(&hint, area.w - 2.0 * s(16.0), |text| p.measure(text, body));

    let (title_h, body_h) = (p.line_height(title) + s(4.0), p.line_height(body) + s(2.0));
    let icon = s(24.0);
    let total = icon + s(10.0) + title_h + body_h * lines.len() as f32;
    let mut y = (area.y + (area.h - total) / 2.0).round();
    if y < list_top(area, scale) {
        return;
    }
    let spot = Rect::new(area.x, y, area.w, icon);
    icons::search(p, spot, icon, theme.muted, theme.background);
    y += icon + s(10.0);
    let mut centered = |text: &str, y: f32, style: TextStyle| {
        let x = area.x + ((area.w - p.measure(text, style)) / 2.0).round();
        p.text(x, y, text, style);
    };
    centered("What are you looking for?", y, title);
    y += title_h;
    for line in &lines {
        centered(line, y, body);
        y += body_h;
    }
}

/// Splits `text` at its spaces into lines up to `width` wide.
fn wrap(text: &str, width: f32, mut measure: impl FnMut(&str) -> f32) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        if let Some(last) = lines.last_mut() {
            let longer = format!("{last} {word}");
            if measure(&longer) <= width {
                *last = longer;
                continue;
            }
        }
        lines.push(word.to_owned());
    }
    lines
}

fn folder_name(root: Option<&Path>) -> String {
    let Some(root) = root else { return String::new() };
    root.file_name()
        .map_or_else(|| root.display().to_string(), |name| name.to_string_lossy().into_owned())
}

fn list_top(area: Rect, scale: f32) -> f32 {
    let query = query_box(area, scale);
    query.y + query.h + (STATUS_HEIGHT * scale).round()
}

fn visible_rows(area: Rect, scale: f32) -> usize {
    let room = area.y + area.h - list_top(area, scale);
    (room / (ROW_HEIGHT * scale).round()).floor().max(1.0) as usize
}

/// The name of a file and the folder it is in, from `root`.
fn split_path(path: &Path, root: Option<&Path>) -> (String, String) {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let folder = path.parent().unwrap_or(path);
    let folder = root.and_then(|root| folder.strip_prefix(root).ok()).unwrap_or(folder);
    (name, folder.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::find_files::FoundLine;

    const AREA: Rect = Rect::new(0.0, 100.0, 240.0, 24.0 + 32.0 + 26.0 + 22.0 * 3.0);

    fn file(name: &str, lines: &[usize]) -> FoundFile {
        let found = |&line: &usize| FoundLine {
            line,
            range: 2..4,
            snippet: "x ab y".to_owned(),
            mark: 2..4,
        };
        FoundFile { path: PathBuf::from(name), lines: lines.iter().map(found).collect() }
    }

    fn searched() -> FileSearch {
        let mut search = FileSearch::default();
        let files = vec![file("a.rs", &[1, 5]), file("b.rs", &[9])];
        search.receive(Batch { id: 0, files, done: true });
        search
    }

    #[test]
    fn lists_files_with_their_lines_and_folds_them() {
        let mut search = searched();
        assert_eq!(
            search.rows,
            [
                Row::Root,
                Row::File(0),
                Row::Line(0, 0),
                Row::Line(0, 1),
                Row::File(1),
                Row::Line(1, 0)
            ]
        );
        assert_eq!(search.status(), "3 results in 2 files");
        assert_eq!(search.click(1), None);
        assert_eq!(search.rows, [Row::Root, Row::File(0), Row::File(1), Row::Line(1, 0)]);
        let target = search.click(3).expect("a line");
        assert_eq!((target.path, target.line, target.range), ("b.rs".into(), 9, 2..4));
        search.click(0);
        assert_eq!(search.rows, [Row::Root], "all folded");
    }

    #[test]
    fn results_of_an_older_search_are_dropped() {
        let mut search = searched();
        search.latest.store(3, Ordering::Relaxed);
        search.receive(Batch { id: 2, files: vec![file("old.rs", &[1])], done: true });
        assert_eq!(search.files.len(), 2);
        // The first results of a new search replace what was shown.
        search.outdated = true;
        search.receive(Batch { id: 3, files: Vec::new(), done: true });
        assert_eq!(search.status(), "No results");
    }

    #[test]
    fn steps_over_the_lines_and_scrolls_to_them() {
        let mut search = searched();
        assert_eq!(search.open_selected().map(|t| t.line), Some(1), "the first one");
        search.selected = None;
        for expected in [2, 3, 5, 5] {
            search.step(true, AREA, 1.0);
            assert_eq!(search.selected, Some(expected));
        }
        assert_eq!(search.scroll, 3, "three rows fit");
        search.step(false, AREA, 1.0);
        search.step(false, AREA, 1.0);
        assert_eq!((search.selected, search.scroll), (Some(2), 1));
    }

    #[test]
    fn finds_the_box_and_the_rows_under_the_pointer() {
        let search = searched();
        assert_eq!(search.hit(AREA, 1.0, 50.0, 140.0), Some(Hit::Query));
        assert_eq!(search.hit(AREA, 1.0, 215.0, 140.0), Some(Hit::Regex));
        assert_eq!(search.hit(AREA, 1.0, 190.0, 140.0), Some(Hit::Case));
        assert_eq!(search.hit(AREA, 1.0, 50.0, 110.0), None, "the label");
        assert_eq!(search.hit(AREA, 1.0, 50.0, 170.0), None, "the status line");
        assert_eq!(search.hit(AREA, 1.0, 50.0, 183.0), Some(Hit::Row(0)));
        assert_eq!(search.hit(AREA, 1.0, 50.0, 183.0 + 44.0), Some(Hit::Row(2)));
        assert_eq!(search.hit(AREA, 1.0, 300.0, 183.0), None);
    }

    #[test]
    fn short_queries_are_not_searched() {
        let mut search = searched();
        search.query.insert("a");
        search.start(PathBuf::from("."), |_| panic!("nothing to search"));
        assert_eq!((search.state, search.rows.len()), (State::Idle, 0));
    }

    #[test]
    fn a_wrong_expression_says_so() {
        let mut search = searched();
        search.toggle(Hit::Regex);
        search.query.insert("(ab");
        search.start(PathBuf::from("."), |_| panic!("nothing to search"));
        assert_eq!((search.status(), search.rows.len()), ("Not a valid expression".to_owned(), 0));
    }

    #[test]
    fn messages_wrap_at_spaces() {
        let lines = wrap("uno dos tres", 7.0, |text| text.len() as f32);
        assert_eq!(lines, ["uno dos", "tres"]);
    }
}
