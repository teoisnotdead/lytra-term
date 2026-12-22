use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg};
use alacritty_terminal::grid::{Dimensions, Grid, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::{self, Term, TermMode};
use alacritty_terminal::tty;
use alacritty_terminal::vte::ansi::{CursorShape as VteCursorShape, CursorStyle};
use lytra_term_config::Theme;
use lytra_term_core::{
    BlockView, CellSize, CellStyle, CellView, CursorShape, CursorView, GridSize, ScreenSnapshot,
    SessionId,
};

use crate::color::ColorResolver;
use crate::find::{self, TextMatch};
use crate::input::{InputMode, MouseReport};
use crate::integration::{BlockMark, assemble_blocks, parse_block_uri};
use crate::shell::ShellCommand;

/// Something that happened in a session that the UI may need to react to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionEvent {
    /// New output is available: the session should be redrawn.
    Wakeup,
    /// The program set the window title.
    Title(String),
    /// The program asked to reset the title.
    ResetTitle,
    /// The terminal must answer a query (e.g. cursor position): write this
    /// back with [`Session::write`].
    PtyWrite(String),
    /// The program asked to copy text to the clipboard (OSC 52).
    ClipboardStore(String),
    Bell,
    /// The shell process ended.
    Exited,
}

/// Port through which sessions notify the UI. It is called from the PTY
/// reader thread, so implementations must be cheap and thread-safe
/// (typically: post a message to the UI event loop).
pub trait SessionObserver: Send + Sync + 'static {
    fn on_event(&self, id: SessionId, event: SessionEvent);
}

/// How to start a session.
#[derive(Debug, Clone, Default)]
pub struct SpawnOptions {
    /// `None` uses [`crate::default_shell`].
    pub shell: Option<ShellCommand>,
    pub working_directory: Option<PathBuf>,
    pub scrollback_lines: usize,
}

#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    #[error("could not start the shell: {0}")]
    Spawn(#[source] std::io::Error),
}

/// A cell position in the visible viewport (row 0 is the top line shown).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GridPoint {
    pub col: u16,
    pub row: u16,
}

/// A link in the terminal's text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// Where it goes. It comes from a program, so it can be anything.
    pub uri: String,
    /// The visible cells its text takes.
    pub cells: Vec<GridPoint>,
}

/// One shell process with its terminal state.
pub struct Session {
    id: SessionId,
    term: Arc<FairMutex<Term<Listener>>>,
    sender: EventLoopSender,
    grid: GridSize,
    cell: CellSize,
}

impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Session").field("id", &self.id).field("grid", &self.grid).finish()
    }
}

impl Session {
    pub fn spawn(
        id: SessionId,
        options: &SpawnOptions,
        grid: GridSize,
        cell: CellSize,
        observer: Arc<dyn SessionObserver>,
    ) -> Result<Self, SessionError> {
        let shell = options.shell.clone().or_else(crate::default_shell);

        let mut env = HashMap::from([
            ("TERM".to_owned(), "xterm-256color".to_owned()),
            ("COLORTERM".to_owned(), "truecolor".to_owned()),
            ("TERM_PROGRAM".to_owned(), "lytra-term".to_owned()),
        ]);
        let shell = shell.map(|cmd| {
            env.extend(cmd.env);
            tty::Shell::new(cmd.program, cmd.args)
        });

        let pty_options = tty::Options {
            shell,
            working_directory: options.working_directory.clone(),
            drain_on_exit: true,
            env,
            #[cfg(windows)]
            escape_args: true,
        };

        let pty =
            tty::new(&pty_options, window_size(grid, cell), id.0).map_err(SessionError::Spawn)?;

        let listener = Listener { id, observer };
        let config = term::Config {
            scrolling_history: options.scrollback_lines,
            // A thin bar, like modern editors; programs can still change it.
            default_cursor_style: CursorStyle { shape: VteCursorShape::Beam, blinking: false },
            ..term::Config::default()
        };
        let term = Arc::new(FairMutex::new(Term::new(config, &Dims(grid), listener.clone())));

        let event_loop = EventLoop::new(Arc::clone(&term), listener, pty, true, false)
            .map_err(SessionError::Spawn)?;
        let sender = event_loop.channel();
        // The reader thread runs until the shell exits or we send Shutdown.
        drop(event_loop.spawn());

        Ok(Self { id, term, sender, grid, cell })
    }

    pub fn id(&self) -> SessionId {
        self.id
    }

    pub fn grid_size(&self) -> GridSize {
        self.grid
    }

    /// Sends bytes to the shell (keyboard input, query answers).
    pub fn write(&self, bytes: impl Into<Cow<'static, [u8]>>) {
        let bytes = bytes.into();
        if bytes.is_empty() {
            return;
        }
        if let Err(err) = self.sender.send(Msg::Input(bytes)) {
            log::debug!("session {:?}: write after exit: {err:?}", self.id);
        }
    }

    /// Typing jumps back to the live output, like every terminal does.
    pub fn write_user_input(&self, bytes: impl Into<Cow<'static, [u8]>>) {
        {
            let mut term = self.term.lock();
            if term.grid().display_offset() != 0 {
                term.scroll_display(Scroll::Bottom);
            }
            term.selection = None;
        }
        self.write(bytes);
    }

    pub fn resize(&mut self, grid: GridSize, cell: CellSize) {
        if grid == self.grid && cell == self.cell {
            return;
        }
        self.grid = grid;
        self.cell = cell;
        {
            let mut term = self.term.lock();
            drop_stale_headers(&mut term);
            // On Windows it is ConPTY who paints, and it wraps on its own.
            if !cfg!(windows) {
                keep_prompt_rows(&mut term, usize::from(grid.cols));
            }
            term.resize(Dims(grid));
        }
        if let Err(err) = self.sender.send(Msg::Resize(window_size(grid, cell))) {
            log::debug!("session {:?}: resize after exit: {err:?}", self.id);
        }
    }

    /// Scrolls the viewport through the history; positive goes up.
    pub fn scroll(&self, lines: i32) {
        self.term.lock().scroll_display(Scroll::Delta(lines));
    }

    /// Where `query` appears in the screen and its history, oldest first.
    pub fn find(&self, query: &str) -> Vec<TextMatch> {
        find::find(&self.term.lock(), query)
    }

    /// The first visible row, counted like [`TextMatch`] does.
    pub fn view_top(&self) -> usize {
        let term = self.term.lock();
        term.grid().history_size() - term.grid().display_offset()
    }

    /// Scrolls so that row `row` of the text shows at `at` in the viewport,
    /// as far as there is text.
    pub fn scroll_to(&self, row: usize, at: u16) {
        let mut term = self.term.lock();
        let grid = term.grid();
        let target = (grid.history_size() + usize::from(at)).saturating_sub(row);
        let delta = target as i64 - grid.display_offset() as i64;
        term.scroll_display(Scroll::Delta(i32::try_from(delta).unwrap_or(0)));
    }

    pub fn scroll_to_bottom(&self) {
        self.term.lock().scroll_display(Scroll::Bottom);
    }

    /// The view is up in the history while the shell waits for a command
    /// below it.
    pub fn prompt_below(&self) -> bool {
        let term = self.term.lock();
        term.grid().display_offset() != 0 && find::prompt_line(&term).is_some()
    }

    pub fn input_mode(&self) -> InputMode {
        let term = self.term.lock();
        let mode = term.mode();
        InputMode {
            app_cursor: mode.contains(TermMode::APP_CURSOR),
            bracketed_paste: mode.contains(TermMode::BRACKETED_PASTE),
            alternate_scroll: mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL),
            mouse_drag: mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION),
            mouse_motion: mode.contains(TermMode::MOUSE_MOTION),
            mouse: mode.intersects(TermMode::MOUSE_MODE).then(|| {
                if mode.contains(TermMode::SGR_MOUSE) {
                    MouseReport::Sgr
                } else {
                    MouseReport::Legacy
                }
            }),
        }
    }

    /// A program draws on the whole screen (vim, less, Claude Code).
    pub fn full_screen(&self) -> bool {
        self.term.lock().mode().contains(TermMode::ALT_SCREEN)
    }

    /// Starts a text selection at a viewport position.
    pub fn start_selection(&self, at: GridPoint, side_right: bool) {
        let mut term = self.term.lock();
        let point = viewport_to_grid(&term, at);
        term.selection = Some(Selection::new(SelectionType::Simple, point, side(side_right)));
    }

    /// Extends the current selection to a viewport position.
    pub fn update_selection(&self, at: GridPoint, side_right: bool) {
        let mut term = self.term.lock();
        let point = viewport_to_grid(&term, at);
        if let Some(selection) = term.selection.as_mut() {
            selection.update(point, side(side_right));
        }
    }

    /// The link at a viewport position, if its text has one there.
    pub fn link_at(&self, at: GridPoint) -> Option<Link> {
        let term = self.term.lock();
        let offset = i32::try_from(term.grid().display_offset()).unwrap_or(i32::MAX);
        let (uri, points) = crate::link::link_at(&term, viewport_to_grid(&term, at))?;
        let cells = points
            .into_iter()
            .filter_map(|point| viewport_position(point, offset))
            .filter(|&(_, row)| row < self.grid.rows)
            .map(|(col, row)| GridPoint { col, row })
            .collect();
        Some(Link { uri, cells })
    }

    pub fn clear_selection(&self) {
        self.term.lock().selection = None;
    }

    pub fn selection_text(&self) -> Option<String> {
        self.term.lock().selection_to_string().filter(|text| !text.is_empty())
    }

    /// Fills `out` with what is currently visible.
    pub fn snapshot(&self, theme: &Theme, out: &mut ScreenSnapshot) {
        let term = self.term.lock();
        let content = term.renderable_content();
        let colors = ColorResolver::new(theme, content.colors);
        let offset = i32::try_from(content.display_offset).unwrap_or(i32::MAX);

        out.reset(self.grid, theme.foreground, theme.background);

        for indexed in content.display_iter {
            let cell = indexed.cell;
            if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }
            let Some((col, row)) = viewport_position(indexed.point, offset) else {
                continue;
            };
            let (fg, mut bg) = colors.cell_colors(cell);
            if content.selection.is_some_and(|s| s.contains(indexed.point)) {
                bg = theme.selection;
            }
            let ch = if cell.flags.contains(Flags::HIDDEN) { ' ' } else { cell.c };
            if let Some(slot) = out.get_mut(col, row) {
                let mut style = style(cell.flags);
                // The mark after a character that asks for its emoji: ☺️.
                let emoji = cell.zerowidth().is_some_and(|marks| marks.contains(&'\u{fe0f}'));
                style.set(CellStyle::EMOJI, emoji);
                *slot = CellView { ch, fg, bg, style };
            }
        }

        let shape = match content.cursor.shape {
            VteCursorShape::Hidden => None,
            VteCursorShape::Block => Some(CursorShape::Block),
            VteCursorShape::HollowBlock => Some(CursorShape::HollowBlock),
            VteCursorShape::Beam => Some(CursorShape::Beam),
            VteCursorShape::Underline => Some(CursorShape::Underline),
        };
        out.caret = viewport_position(content.cursor.point, offset);
        out.cursor = shape.zip(out.caret).map(|(shape, (col, row))| CursorView {
            col,
            row,
            shape,
            color: theme.accent,
        });

        for row in 0..self.grid.rows {
            for piece in loose_pieces(term.grid(), i32::from(row) - offset) {
                for col in piece {
                    if let Some(slot) = u16::try_from(col).ok().and_then(|c| out.get_mut(c, row)) {
                        slot.ch = ' ';
                    }
                }
            }
        }

        out.blocks = blocks(&term, offset);
        // Headers are a bit fainter than the text, whatever the theme (the
        // integration cannot know its colors); the command line, right below
        // each one, is drawn bold.
        let faint = theme.foreground.mix(theme.background, HEADER_FAINT);
        let blocks = std::mem::take(&mut out.blocks);
        for block in &blocks {
            for row in block.top..block.top + i32::from(block.header_rows) {
                let Ok(row) = u16::try_from(row) else { continue };
                for col in 0..self.grid.cols {
                    if let Some(cell) = out.get_mut(col, row) {
                        cell.fg = faint;
                    }
                }
            }
            if let Ok(row) = u16::try_from(block.top + i32::from(block.header_rows)) {
                for col in 0..self.grid.cols {
                    if let Some(cell) = out.get_mut(col, row) {
                        cell.style |= CellStyle::BOLD;
                    }
                }
            }
        }
        out.blocks = blocks;
    }
}

/// Lines searched above and below the viewport for the headers of blocks
/// that are only partly visible.
const BLOCK_SCAN_LIMIT: i32 = 5000;
/// How far the text of the headers goes towards the background.
const HEADER_FAINT: f32 = 0.24;
/// Rows a wrapped header may take, at most.
const MAX_HEADER_ROWS: u16 = 8;

/// The tag of the header this cell is part of.
fn header_tag(grid: &Grid<Cell>, line: i32, col: usize) -> Option<BlockMark> {
    parse_block_uri(grid[Line(line)][Column(col)].hyperlink()?.uri())
}

/// The columns of `line` with pieces of a header whose start is gone.
///
/// While a pane is being dragged, the terminal and ConPTY each wrap the text
/// for a moment in their own way, and ConPTY paints over what it believes is
/// there: the end of a wrapped header, "n)", can stay without the rest.
fn loose_pieces(grid: &Grid<Cell>, line: i32) -> Vec<Range<usize>> {
    let cols = grid.columns();
    let mut pieces = Vec::new();
    let mut col = 0;
    while col < cols {
        let Some(tag) = header_tag(grid, line, col) else {
            col += 1;
            continue;
        };
        // Up to the end of the link, or to where another header starts.
        let from = col;
        col += 1;
        while col < cols && header_tag(grid, line, col).is_some_and(|tag| !tag.start) {
            col += 1;
        }
        if !tag.start && !(from == 0 && goes_on_from_above(grid, line)) {
            pieces.push(from..col);
        }
    }
    pieces
}

/// Whether the header text at the left of `line` starts in a row above.
fn goes_on_from_above(grid: &Grid<Cell>, line: i32) -> bool {
    let cols = grid.columns();
    let oldest = -i32::try_from(grid.history_size()).unwrap_or(0);
    for above in (oldest..line).rev() {
        // A wide character that did not fit leaves the last column empty.
        let end = if header_tag(grid, above, cols - 1).is_some() { cols } else { cols - 1 };
        for col in (0..end).rev() {
            match header_tag(grid, above, col) {
                Some(tag) if tag.start => return true,
                Some(_) => {}
                None => return false,
            }
        }
    }
    false
}

/// Blanks the pieces of old header copies in the history.
///
/// When a pane gets narrower, the first rows of a header that now wraps go
/// to the history, and then ConPTY paints the whole header again below them
/// (see [`blocks`]). Those rows still say that their text goes on in the next
/// one: in a wider pane they would join the new copy, "~\\lytra-te~\\lytra-term",
/// and its end could be left alone on a row of its own.
fn drop_stale_headers<T>(term: &mut Term<T>) {
    let grid = term.grid_mut();
    let cols = grid.columns();
    let oldest = -i32::try_from(grid.history_size()).unwrap_or(0);
    let mut stale = Vec::new();
    {
        let grid = &*grid;
        let tagged = |line: i32| {
            let link = grid[Line(line)][Column(0)].hyperlink();
            link.is_some_and(|link| parse_block_uri(link.uri()).is_some())
        };
        let text = |line: i32| (0..cols).map(move |col| grid[Line(line)][Column(col)].c);
        // Where the copy being looked at starts: rows with the tag and
        // nothing between them. The first row again means a new copy.
        let mut start = None;
        for line in oldest..=0 {
            if !tagged(line) {
                start = None;
                continue;
            }
            match start {
                Some(first) if text(first).eq(text(line)) => {
                    stale.extend(first..line);
                    start = Some(line);
                }
                Some(_) => {}
                None => start = Some(line),
            }
        }
    }
    for line in stale {
        for col in 0..cols {
            grid[Line(line)][Column(col)] = Cell::default();
        }
    }
    // Only in the history: ConPTY paints the screen again after a resize.
    for line in oldest..0 {
        for piece in loose_pieces(grid, line) {
            for col in piece {
                grid[Line(line)][Column(col)] = Cell::default();
            }
        }
    }
}

/// Before the width changes to `cols`: keeps a waiting prompt that its shell
/// will paint again (Zsh) on as many rows as it takes now.
///
/// Zsh goes up the rows the prompt took in the old width, clears from there
/// and paints it. If the terminal wrapped the header for the new width, that
/// would be too far in a wider pane, erasing the block above, and too little
/// in a narrower one, leaving old rows behind. So its rows are cut, not
/// wrapped, for the moment Zsh takes.
fn keep_prompt_rows<T>(term: &mut Term<T>, cols: usize) {
    let now = term.columns();
    let Some(top) = find::prompt_line(term).filter(|_| cols != now) else {
        return;
    };
    let last = term.bottommost_line().0;
    let grid = term.grid_mut();
    if !header_tag(grid, top, 0).is_some_and(|tag| tag.repainted) {
        return;
    }
    for line in top..=last {
        let row = &mut grid[Line(line)];
        row[Column(now - 1)].flags.remove(Flags::WRAPLINE);
        for col in cols..now {
            row[Column(col)] = Cell::default();
        }
        // Half of a wide character.
        if cols < now && row[Column(cols - 1)].flags.contains(Flags::WIDE_CHAR) {
            row[Column(cols - 1)] = Cell::default();
        }
    }
}

/// Finds the command blocks touching the viewport (see [`crate::integration`]).
fn blocks<T>(term: &Term<T>, display_offset: i32) -> Vec<BlockView> {
    let grid = term.grid();
    let cols = grid.columns();
    let oldest = -i32::try_from(grid.history_size()).unwrap_or(0);
    let tagged = |line: i32| {
        let link = grid[Line(line)][Column(0)].hyperlink()?;
        parse_block_uri(link.uri())
    };
    let has_text = |line: i32, col: usize| {
        let ch = grid[Line(line)][Column(col)].c;
        ch != ' ' && ch != '\0'
    };
    // The header is long enough to wrap in a narrow pane; its continuation
    // carries the same link but is not a header of its own. The terminal
    // marks the wrap, but after a resize ConPTY repaints the screen as
    // plain lines, so a line that fills the whole width also counts as
    // wrapped.
    //
    // That repaint also leaves the old (reflowed) copy of the header in the
    // scrollback, cut short, right above the new one, which then looks like
    // its continuation. The new copy repeats the first line of the old one;
    // a real continuation never does, so that starts a header of its own.
    let wraps = |line: i32| {
        grid[Line(line)][Column(cols - 1)].flags.contains(Flags::WRAPLINE)
            || has_text(line, cols - 1)
    };
    let row_text = |line: i32| (0..cols).map(|c| grid[Line(line)][Column(c)].c).collect::<String>();
    // A continuation carries the link itself (the line under a header, where
    // the command goes, does not).
    let continues = |line: i32| {
        let joined =
            |l: i32| l > oldest && tagged(l).is_some() && tagged(l - 1).is_some() && wraps(l - 1);
        if !joined(line) {
            return false;
        }
        let mut start = line - 1;
        while line - start < i32::from(MAX_HEADER_ROWS) && joined(start) {
            start -= 1;
        }
        row_text(start) != row_text(line)
    };
    let header_at = |line: i32| {
        if continues(line) {
            return None;
        }
        tagged(line).filter(|mark| mark.start).map(|mark| (line, mark))
    };
    let last = i32::try_from(grid.screen_lines()).unwrap_or(1) - 1;
    let first_visible = -display_offset;
    let last_visible = last - display_offset;

    let mut headers = Vec::new();
    headers.extend(
        (oldest.max(first_visible - BLOCK_SCAN_LIMIT)..first_visible).rev().find_map(header_at),
    );
    headers.extend((first_visible..=last_visible).filter_map(header_at));
    headers
        .extend((last_visible + 1..=last.min(last_visible + BLOCK_SCAN_LIMIT)).find_map(header_at));
    // The last piece of a repainted header may lose the link: an untagged
    // line with text right after a header line that fills the width is part
    // of it.
    let spills_into = |line: i32| {
        tagged(line).is_none()
            && has_text(line - 1, cols - 1)
            && (0..cols).any(|c| has_text(line, c))
    };
    let mut blocks = assemble_blocks(&headers, last, display_offset);
    for block in &mut blocks {
        let line = block.top - display_offset;
        let mut rows = 1;
        while rows < MAX_HEADER_ROWS
            && line + i32::from(rows) <= last
            && (continues(line + i32::from(rows)) || spills_into(line + i32::from(rows)))
        {
            rows += 1;
        }
        block.header_rows = rows;
    }
    blocks
}

impl Drop for Session {
    fn drop(&mut self) {
        // Ends the reader thread, which closes the PTY and the shell.
        let _ = self.sender.send(Msg::Shutdown);
    }
}

fn style(flags: Flags) -> CellStyle {
    let mut style = CellStyle::empty();
    style.set(CellStyle::BOLD, flags.contains(Flags::BOLD));
    style.set(CellStyle::ITALIC, flags.contains(Flags::ITALIC));
    style.set(CellStyle::UNDERLINE, flags.intersects(Flags::ALL_UNDERLINES));
    style.set(CellStyle::STRIKEOUT, flags.contains(Flags::STRIKEOUT));
    style.set(CellStyle::WIDE, flags.contains(Flags::WIDE_CHAR));
    style
}

fn side(right: bool) -> Side {
    if right { Side::Right } else { Side::Left }
}

/// Grid line (negative = history) to viewport row, if it is visible.
fn viewport_position(point: Point, display_offset: i32) -> Option<(u16, u16)> {
    let row = u16::try_from(point.line.0 + display_offset).ok()?;
    let col = u16::try_from(point.column.0).ok()?;
    Some((col, row))
}

fn viewport_to_grid<T>(term: &Term<T>, at: GridPoint) -> Point {
    let offset = i32::try_from(term.grid().display_offset()).unwrap_or(i32::MAX);
    let max_col = term.columns().saturating_sub(1);
    let max_line = i32::try_from(term.screen_lines()).unwrap_or(i32::MAX) - 1;
    Point::new(
        Line(i32::from(at.row).min(max_line) - offset),
        Column(usize::from(at.col).min(max_col)),
    )
}

fn window_size(grid: GridSize, cell: CellSize) -> WindowSize {
    WindowSize {
        num_lines: grid.rows,
        num_cols: grid.cols,
        cell_width: cell.width.round() as u16,
        cell_height: cell.height.round() as u16,
    }
}

/// Grid dimensions in the shape `alacritty_terminal` expects.
struct Dims(GridSize);

impl Dimensions for Dims {
    fn total_lines(&self) -> usize {
        self.screen_lines()
    }

    fn screen_lines(&self) -> usize {
        usize::from(self.0.rows)
    }

    fn columns(&self) -> usize {
        usize::from(self.0.cols)
    }
}

/// Adapter from `alacritty_terminal` events to [`SessionEvent`]s.
#[derive(Clone)]
struct Listener {
    id: SessionId,
    observer: Arc<dyn SessionObserver>,
}

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        let event = match event {
            Event::Wakeup => SessionEvent::Wakeup,
            Event::Title(title) => SessionEvent::Title(title),
            Event::ResetTitle => SessionEvent::ResetTitle,
            Event::PtyWrite(text) => SessionEvent::PtyWrite(text),
            Event::ClipboardStore(_, text) => SessionEvent::ClipboardStore(text),
            Event::Bell => SessionEvent::Bell,
            Event::Exit | Event::ChildExit(_) => SessionEvent::Exited,
            Event::MouseCursorDirty
            | Event::ClipboardLoad(..)
            | Event::ColorRequest(..)
            | Event::TextAreaSizeRequest(_)
            | Event::CursorBlinkingChange => return,
        };
        self.observer.on_event(self.id, event);
    }
}

#[cfg(test)]
mod tests {
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::term::Config;
    use alacritty_terminal::vte::ansi::{Processor, StdSyncHandler};

    use super::*;

    fn lines(term: &Term<VoidListener>) -> Vec<String> {
        let grid = term.grid();
        let oldest = -(grid.history_size() as i32);
        (oldest..grid.screen_lines() as i32)
            .map(|line| {
                let row = &grid[Line(line)];
                let text: String = (0..grid.columns()).map(|col| row[Column(col)].c).collect();
                text.trim_end().to_owned()
            })
            .collect()
    }

    /// A header like the scripts write it.
    fn tagged(header: &str) -> String {
        let link = "\x1b]8;;lytra-term:block?s=-";
        format!("{link}&t=1\x1b\\{}{link}\x1b\\{}", &header[..1], &header[1..])
    }

    #[test]
    fn pieces_without_the_start_of_their_header_are_found() {
        let dims = Dims(GridSize { cols: 10, rows: 6 });
        let mut term = Term::new(Config::default(), &dims, VoidListener);
        let link = "\x1b]8;;lytra-term:block?s=-\x1b\\";
        let end = "\x1b]8;;\x1b\\";
        let output = format!(
            "{link}n){end}\r\nab {link}n){end} c\r\n{link}n){}{end}\r\n{}{end}",
            tagged("~\\x"),
            tagged("~\\lytra git:(main)"),
        );
        Processor::<StdSyncHandler>::new().advance(&mut term, output.as_bytes());
        let pieces: Vec<_> = (0..6)
            .flat_map(|line| {
                loose_pieces(term.grid(), line).into_iter().map(move |p| (line, p.start, p.end))
            })
            .collect();
        // The last header wraps: its second row is not a loose piece.
        assert_eq!(lines(&term)[4], "t:(main)");
        assert_eq!(pieces, [(0, 0, 2), (1, 3, 5), (2, 0, 2)]);
        let tops: Vec<_> = blocks(&term, 0).iter().map(|b| b.top).collect();
        assert_eq!(tops, [3]);
    }

    /// What Zsh 5.9 writes, recorded from the real one: when the width
    /// changes it goes up the rows its prompt took before the change.
    #[test]
    fn zsh_paints_its_prompt_over_the_old_one() {
        let header = format!("/private/var/{} git:(feat/x)", "x".repeat(76));
        let prompt = {
            let link = "\x1b]8;;lytra-term:block?s=-";
            let (first, rest) = header.split_at(1);
            format!("\r\n{link}&t=1&r=1\x07{first}{link}\x07{rest}\x1b]8;;\x07\r\n")
        };
        let dims = |cols| Dims(GridSize { cols, rows: 30 });
        let mut cols: u16 = 180;
        let mut term = Term::new(Config::default(), &dims(cols), VoidListener);
        let mut parser = Processor::<StdSyncHandler>::new();
        parser.advance(&mut term, format!("{prompt}echo hola\r\nhola\r\n{prompt}").as_bytes());
        for next in [40, 100, 25, 24, 180] {
            keep_prompt_rows(&mut term, usize::from(next));
            term.resize(dims(next));
            let up = 1 + header.len().div_ceil(usize::from(cols));
            parser.advance(&mut term, format!("\r\x1b[{up}A\x1b[J{prompt}").as_bytes());
            cols = next;
            assert_eq!(blocks(&term, 0).len(), 2, "{next}: {:#?}", lines(&term));
        }
        let text = lines(&term);
        assert_eq!(text[..7], ["", &header, "echo hola", "hola", "", &header, ""]);
        assert_eq!(term.grid().cursor.point, Point::new(Line(6), Column(0)));
    }

    #[test]
    fn old_header_copies_do_not_join_the_new_one() {
        let header = r"~\Desktop\lytra-term git:(main)";
        let dims = |cols, rows| Dims(GridSize { cols, rows });
        let mut term = Term::new(Config::default(), &dims(29, 2), VoidListener);
        // What is left after narrowing: the first row of the old copy, which
        // goes on in the new one.
        let output = format!(
            "antes\r\n\r\n{}{}\x1b]8;;\x1b\\\r\nls\r\nuno\r\ndos",
            tagged(&header[..29]),
            tagged(header)
        );
        Processor::<StdSyncHandler>::new().advance(&mut term, output.as_bytes());
        assert_eq!(lines(&term)[2..5], [&header[..29], &header[..29], "n)"]);

        drop_stale_headers(&mut term);
        term.resize(dims(92, 2));
        assert_eq!(lines(&term), ["antes", "", "", header, "ls", "uno", "dos"]);

        // A header that only wraps keeps all its rows.
        term.resize(dims(29, 2));
        drop_stale_headers(&mut term);
        term.resize(dims(92, 2));
        assert_eq!(lines(&term)[3], header);
    }
}
