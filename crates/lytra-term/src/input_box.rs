//! The Warp-style input box at the bottom of the window.
//!
//! While the shell waits for a command (its prompt is the last block and
//! the cursor sits at the start of the empty line under the header), the
//! prompt is hidden from the terminal and Lytra Term's own [`Editor`] takes the
//! keys; Enter sends the line to the shell. While a command runs, keys go
//! straight to the program and the box only shows where it runs.
//!
//! The terminal grid has [`OVERSCAN`] rows more than fit above the box, so
//! the hidden prompt rows (header and input line) can sit below the visible
//! area instead of leaving a gap.

use std::time::{SystemTime, UNIX_EPOCH};

use lytra_ui_core::{BlockStatus, BlockView, CellView, Rect, ScreenSnapshot};
use lytra_ui_render::{FontKind, Painter, TextStyle};
use lytra_ui_text::editor::Editor;
use lytra_ui_theme::Theme;
use lytra_ui_widgets::ime::Caret;

use crate::highlight::Kind;
use crate::menu::Menu;

/// Extra grid rows hidden under the box (the prompt's header and input line).
pub const OVERSCAN: u16 = 2;

/// The shell is waiting at its prompt; this is what the header says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prompt {
    pub path: String,
    pub branch: Option<String>,
}

/// How a frame of the terminal is shown, decided from its snapshot.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct View {
    /// `Some` while the shell waits for a command: keys go to the editor.
    pub prompt: Option<Prompt>,
    /// Grid rows scrolled out above the visible area.
    pub shift: u16,
    /// Last prompt seen, kept to label the box while a command runs.
    pub last_prompt: Option<Prompt>,
}

/// Hides the waiting prompt from `screen` and decides how to show it.
/// `visible_rows` is how many grid rows fit above the box.
pub fn prepare(
    screen: &mut ScreenSnapshot,
    visible_rows: u16,
    last_prompt: Option<Prompt>,
) -> View {
    let prompt = detect_prompt(screen);
    let content_bottom = match (&prompt, screen.blocks.last()) {
        (Some(_), Some(block)) => {
            let header = block.top;
            let input = header + i32::from(header_rows(screen, block));
            for row in header..=input {
                clear_row(screen, row);
            }
            screen.cursor = None;
            screen.blocks.pop();
            // The blank line before the header is hidden too.
            header - 2
        }
        _ => {
            let last_text = last_text_row(screen);
            let cursor = screen.cursor.map_or(-1, |c| i32::from(c.row));
            last_text.max(cursor)
        }
    };
    let shift = (content_bottom + 1 - i32::from(visible_rows)).clamp(0, i32::from(OVERSCAN));
    View {
        last_prompt: prompt.clone().or(last_prompt),
        prompt,
        shift: u16::try_from(shift).unwrap_or(0),
    }
}

/// The shell is at its prompt when the last block is still open and the
/// cursor is at the start of the line right under its header.
///
/// The console hides the cursor for a moment while it repaints; then the
/// prompt is recognized by the line under the header and everything below
/// it being empty (a running command has its text there). Otherwise keys
/// pressed in that moment would go to the shell instead of the box.
fn detect_prompt(screen: &ScreenSnapshot) -> Option<Prompt> {
    let block = screen.blocks.last().filter(|b| b.status == BlockStatus::Open)?;
    let header = u16::try_from(block.top).ok()?;
    // A long header wraps in a narrow pane; the input line is below all of it.
    let input = header.checked_add(header_rows(screen, block))?;
    let cols = usize::from(screen.size().cols);
    match screen.cursor {
        Some(cursor) if cursor.col != 0 || cursor.row != input => return None,
        Some(_) => {}
        None => {
            let below = usize::from(input) * cols;
            let blank = screen.cells().get(below..)?.iter().all(|c| c.ch == ' ' || c.ch == '\0');
            if !blank || input >= screen.size().rows {
                return None;
            }
        }
    }
    let start = usize::from(header) * cols;
    let end = usize::from(input) * cols;
    let text: String = screen.cells().get(start..end)?.iter().map(|c| c.ch).collect();
    Some(parse_header(text.trim_end()))
}

/// Rows the header of `block` takes. The terminal reports wrapped rows, but
/// after a resize ConPTY may repaint a wrapped header as separate lines; then
/// a row that fills the whole width with text right below it counts as
/// wrapped too.
fn header_rows(screen: &ScreenSnapshot, block: &BlockView) -> u16 {
    let Ok(top) = u16::try_from(block.top) else { return block.header_rows };
    let cols = usize::from(screen.size().cols);
    let row = |r: u16| {
        let start = usize::from(r) * cols;
        screen.cells().get(start..start + cols)
    };
    let text = |c: &CellView| c.ch != ' ' && c.ch != '\0';
    let full = |r: u16| row(r).and_then(|cells| cells.last()).is_some_and(text);
    let has_text = |r: u16| row(r).is_some_and(|cells| cells.iter().any(text));
    let mut rows = 1;
    while rows < MAX_HEADER_ROWS && full(top + rows - 1) && has_text(top + rows) {
        rows += 1;
    }
    rows.max(block.header_rows)
}

/// A header never takes more rows than this, however narrow the pane.
const MAX_HEADER_ROWS: u16 = 8;

/// Splits "~\Desktop\lytra-term git:(master)" into path and branch.
fn parse_header(text: &str) -> Prompt {
    match text.rsplit_once(" git:(") {
        Some((path, rest)) => {
            Prompt { path: path.to_owned(), branch: Some(rest.trim_end_matches(')').to_owned()) }
        }
        None => Prompt { path: text.to_owned(), branch: None },
    }
}

fn clear_row(screen: &mut ScreenSnapshot, row: i32) {
    let Ok(row) = u16::try_from(row) else { return };
    let (fg, bg) = (screen.background, screen.background);
    for col in 0..screen.size().cols {
        if let Some(cell) = screen.get_mut(col, row) {
            *cell = CellView::blank(fg, bg);
        }
    }
}

fn last_text_row(screen: &ScreenSnapshot) -> i32 {
    let cols = usize::from(screen.size().cols.max(1));
    screen
        .cells()
        .chunks(cols)
        .rposition(|row| row.iter().any(|c| c.ch != ' ' && c.ch != '\0'))
        .map_or(-1, |row| row as i32)
}

/// Height of the box for a cell height and display scale.
pub fn height(cell_height: f32, scale: f32) -> f32 {
    ((12.0 + 24.0 + 10.0 + 16.0) * scale + cell_height).round()
}

/// Everything the box needs to draw itself.
#[derive(Debug)]
pub struct BoxView<'a> {
    pub rect: Rect,
    /// Left edge of the text, aligned with the terminal grid.
    pub text_x: f32,
    pub scale: f32,
    pub cell_height: f32,
    pub view: &'a View,
    /// The branch the folder is on now; the header says the one it was on.
    pub branch: Option<&'a str>,
    /// A program has the whole screen: only the folder and branch show, in
    /// the little height left.
    pub strip: bool,
    pub editor: &'a Editor,
    /// Colors of the command line, from [`crate::highlight::spans`].
    pub spans: &'a [(std::ops::Range<usize>, Kind)],
    /// Gray rest of a past command, drawn after the cursor.
    pub suggestion: Option<&'a str>,
    /// History or completions, drawn above the box.
    pub menu: Option<&'a Menu>,
    /// Off during the dark half of a blink.
    pub cursor_visible: bool,
    /// While the shell starts: "Starting PowerShell…", shown in place of
    /// the chips, like Warp.
    pub loading: Option<&'a str>,
}

const ICON_FOLDER: char = '\u{E8B7}';

/// Returns the cursor of the command line, when the box takes one.
pub fn paint<'a>(p: &mut Painter<'_>, theme: &Theme, b: &BoxView<'a>) -> Option<Caret<'a>> {
    let s = |v: f32| (v * b.scale).round();
    let r = b.rect;
    p.rect(r.x, r.y, r.w, r.h, theme.background);
    p.rect(r.x, r.y, r.w, 1.0, theme.border);

    // Chips: folder and git branch.
    let chip_h = s(24.0);
    let chip_y = r.y + if b.strip { ((r.h - chip_h) / 2.0).round() } else { s(12.0) };
    if b.strip && r.h < chip_h {
        return None;
    }
    if let Some(message) = b.loading {
        let style = TextStyle {
            font: FontKind::MonoBold,
            size: b.cell_height * 0.75,
            color: theme.normal[5],
        };
        let y = chip_y + ((chip_h - p.line_height(style)) / 2.0).round();
        p.text(b.text_x, y, message, style);
        if b.cursor_visible {
            let y = chip_y + chip_h + s(10.0);
            p.rect(b.text_x.round(), y, s(2.0).max(2.0), b.cell_height, theme.accent);
        }
        return None;
    }
    let mut x = b.text_x;
    if let Some(prompt) = b.view.prompt.as_ref().or(b.view.last_prompt.as_ref()) {
        let folder_icon = p.has_icons().then_some(ICON_FOLDER);
        // In a narrow pane the branch keeps up to a third of the room and
        // the folder takes the rest.
        let room = (r.x + r.w - (b.text_x - r.x) - x).max(0.0);
        let branch_w = b.branch.map_or(0.0, |branch| {
            s(8.0) + chip_width(p, b.scale, None, branch).min((room / 3.0).floor())
        });
        let at = |x: f32, w: f32| Rect::new(x, chip_y, w, chip_h);
        let path_room = at(x, room - branch_w);
        x += chip(p, theme, path_room, b.scale, folder_icon, &prompt.path, theme.foreground);
        if let Some(branch) = b.branch {
            let rect = at(x + s(8.0), branch_w - s(8.0));
            chip(p, theme, rect, b.scale, None, branch, theme.normal[2]);
        }
    }

    if b.strip {
        return None;
    }

    // The command line.
    let px = b.cell_height * 0.75;
    let y = chip_y + chip_h + s(10.0);
    let line_h =
        p.line_height(TextStyle { font: FontKind::Mono, size: px, color: theme.foreground });
    let text_y = y + ((b.cell_height - line_h) / 2.0).round();
    if b.view.prompt.is_none() {
        let style = TextStyle { font: FontKind::Ui, size: s(12.5), color: theme.muted };
        let hint_y = y + ((b.cell_height - p.line_height(style)) / 2.0).round();
        p.text(b.text_x, hint_y, "Running… keys go to the program", style);
        return None;
    }
    // Colored like Warp: program green, subcommand blue (see `highlight`).
    let text = b.editor.text();
    let mono = |color| TextStyle { font: FontKind::Mono, size: px, color };
    let mut x = b.text_x;
    for (range, kind) in b.spans {
        let color = match kind {
            Kind::Command => theme.normal[2],
            Kind::Subcommand => theme.normal[4],
            Kind::Plain => theme.foreground,
        };
        x += p.text(x, text_y, &text[range.clone()], mono(color));
    }
    if let Some(rest) = b.suggestion {
        p.text(x, text_y, rest, mono(theme.muted));
    }

    let cursor_x = b.text_x + p.measure(b.editor.before_cursor(), mono(theme.foreground));
    if b.cursor_visible {
        p.rect(cursor_x.round(), y, s(2.0).max(2.0), b.cell_height, theme.accent);
    }

    if let Some(menu) = b.menu {
        paint_menu(p, theme, b, menu, mono(theme.foreground));
    }
    Some(Caret {
        x: cursor_x,
        y,
        h: b.cell_height,
        left: b.text_x,
        // Same margin on the right as the text has on the left.
        right: r.x + r.w - (b.text_x - r.x),
        style: mono(theme.foreground),
        background: theme.background,
        column: None,
        after: Some(b.editor.after_cursor()),
    })
}

const ICON_FILE: char = '\u{E8A5}';

/// The list above the box, like Warp: a title, one row per entry (icon,
/// text, and for past commands how long ago they ran), the selected one
/// highlighted, and the keys that drive it at the bottom.
fn paint_menu(p: &mut Painter<'_>, theme: &Theme, b: &BoxView<'_>, menu: &Menu, style: TextStyle) {
    let s = |v: f32| (v * b.scale).round();
    let rows = menu.visible();
    let row_h = (b.cell_height + s(8.0)).round();
    let header_h = s(30.0);
    let footer_h = s(32.0);
    let pad = s(4.0);
    let left = (b.text_x - s(8.0)).max(b.rect.x);
    let max_w = (b.rect.w - 2.0 * (left - b.rect.x)).max(0.0);
    let small = TextStyle { font: FontKind::Ui, size: s(12.0), color: theme.muted };
    // History spans the window like Warp's; completions fit their names.
    let w = if menu.is_history() {
        max_w
    } else {
        let widest = menu.items[rows.clone()]
            .iter()
            .map(|item| p.measure(&item.label, style))
            .fold(0.0_f32, f32::max);
        (widest + s(56.0)).clamp(s(340.0).min(max_w), max_w.min(s(720.0)))
    };
    let h = header_h + rows.len() as f32 * row_h + 2.0 * pad + footer_h;
    let (panel, x0, right) = if menu.is_history() {
        // Docked like Warp's: edge to edge, right on top of the box (whose
        // top border closes it), no rounded corners.
        let panel = Rect::new(b.rect.x, b.rect.y - h, b.rect.w, h);
        p.rect(panel.x, panel.y, panel.w, panel.h, theme.background);
        p.rect(panel.x, panel.y, panel.w, 1.0, theme.border);
        // Same margin on the right as the text has on the left.
        let margin = b.text_x - panel.x;
        (panel, b.text_x, panel.x + panel.w - margin)
    } else {
        // Completions float over the terminal, sized to their names.
        let panel = Rect::new(left, b.rect.y - h - s(6.0), w, h);
        p.rounded_rect(panel, s(6.0), theme.border, 1.0);
        let inner = Rect::new(panel.x + 1.0, panel.y + 1.0, panel.w - 2.0, panel.h - 2.0);
        p.rounded_rect(inner, s(5.0), theme.background, 1.0);
        (panel, panel.x + s(12.0), panel.x + panel.w - s(12.0))
    };

    // Title.
    let title = if menu.is_history() { "HISTORY" } else { "COMPLETIONS" };
    let title_style = TextStyle { font: FontKind::UiBold, size: s(11.5), color: theme.muted };
    p.text(
        x0,
        panel.y + ((header_h - p.line_height(title_style)) / 2.0).round(),
        title,
        title_style,
    );
    p.rect(panel.x + 1.0, panel.y + header_h, panel.w - 2.0, 1.0, theme.border);

    // Rows.
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let text_dy = ((row_h - p.line_height(style)) / 2.0).round();
    let small_dy = ((row_h - p.line_height(small)) / 2.0).round();
    let icon_w = s(22.0);
    for (row, index) in rows.enumerate() {
        let item = &menu.items[index];
        let y = panel.y + header_h + pad + row as f32 * row_h;
        let selected = index == menu.selected;
        if selected {
            let bar = Rect::new(x0 - s(8.0), y, right - x0 + s(16.0), row_h);
            p.rounded_rect(bar, s(4.0), theme.surface, 1.0);
        }
        let icon_rect = Rect::new(x0, y, s(14.0), row_h);
        if menu.is_history() {
            // The same ">" badge as the tabs.
            let badge = icon_rect.centered(s(14.0), s(14.0));
            let color = if selected { theme.foreground } else { theme.muted };
            crate::chrome::terminal_badge(p, badge, color, theme.background);
        } else if p.has_icons() {
            let icon = if item.is_dir { ICON_FOLDER } else { ICON_FILE };
            p.icon(icon_rect, icon, s(12.0), theme.muted);
        }
        let mut max = right - (x0 + icon_w);
        if let Some(time) = item.time {
            let ago = crate::history::ago(time, now);
            let ago_w = p.measure(&ago, small);
            p.text(right - ago_w, y + small_dy, &ago, small);
            max -= ago_w + s(16.0);
        }
        let font = if selected { FontKind::MonoBold } else { FontKind::Mono };
        let color = if item.is_dir { theme.normal[4] } else { theme.foreground };
        let label_style = TextStyle { font, color, ..style };
        p.text_clipped(x0 + icon_w, y + text_dy, &item.label, label_style, max.max(0.0));
    }

    // Keys.
    let footer_y = panel.y + h - footer_h;
    p.rect(panel.x + 1.0, footer_y, panel.w - 2.0, 1.0, theme.border);
    let hints: &[(&[&str], &str)] = if menu.is_history() {
        &[(&["↑", "↓"], "to navigate"), (&["enter"], "to select"), (&["esc"], "to dismiss")]
    } else {
        &[(&["tab"], "next"), (&["enter"], "to select"), (&["esc"], "to dismiss")]
    };
    let key_h = s(18.0);
    let key_y = footer_y + ((footer_h - key_h) / 2.0).round();
    let key_style = TextStyle { font: FontKind::Mono, size: s(11.0), color: theme.foreground };
    let mut x = x0;
    for (keys, what) in hints {
        for key in *keys {
            let key_w = (p.measure(key, key_style) + s(10.0)).max(key_h).round();
            let outer = Rect::new(x, key_y, key_w, key_h);
            p.rounded_rect(outer, s(3.0), theme.border, 1.0);
            let fill = Rect::new(x + 1.0, key_y + 1.0, key_w - 2.0, key_h - 2.0);
            p.rounded_rect(fill, s(2.0), theme.surface, 1.0);
            // Arrows are drawn: the font's are tiny.
            if let arrow @ ("↑" | "↓") = *key {
                lytra_ui_widgets::icons::arrow(p, outer, s(12.0), arrow == "↑", theme.foreground);
            } else {
                let tw = p.measure(key, key_style);
                let ty = key_y + ((key_h - p.line_height(key_style)) / 2.0).round();
                p.text(x + ((key_w - tw) / 2.0).round(), ty, key, key_style);
            }
            x += key_w + s(4.0);
        }
        let ty = footer_y + ((footer_h - p.line_height(small)) / 2.0).round();
        x += s(2.0) + p.text(x + s(2.0), ty, what, small) + s(16.0);
    }
}

fn chip_style(scale: f32, color: lytra_ui_core::Rgb) -> TextStyle {
    TextStyle { font: FontKind::Mono, size: (12.0 * scale).round(), color }
}

/// Width of a chip that shows all of `text`.
fn chip_width(p: &mut Painter<'_>, scale: f32, icon: Option<char>, text: &str) -> f32 {
    let s = |v: f32| (v * scale).round();
    let icon_w = if icon.is_some() { s(18.0) } else { 0.0 };
    let style = chip_style(scale, lytra_ui_core::Rgb::default());
    2.0 * s(8.0) + icon_w + p.measure(text, style).ceil()
}

/// A rounded chip with a 1px border, as wide as its text but not more than
/// `rect`; returns its width. A text that does not fit loses its start: the
/// end of a path says more.
fn chip(
    p: &mut Painter<'_>,
    theme: &Theme,
    rect: Rect,
    scale: f32,
    icon: Option<char>,
    text: &str,
    color: lytra_ui_core::Rgb,
) -> f32 {
    let s = |v: f32| (v * scale).round();
    let Rect { x, y, h, .. } = rect;
    let style = chip_style(scale, color);
    let icon_w = if icon.is_some() { s(18.0) } else { 0.0 };
    let full = chip_width(p, scale, icon, text);
    let advance = p.measure("0", style).max(1.0);
    let fit = ((rect.w - 2.0 * s(8.0) - icon_w) / advance).max(0.0) as usize;
    let shown = if full > rect.w { keep_end(text, fit) } else { text.to_owned() };
    let w = full.min(rect.w);
    if w < 2.0 * s(8.0) + icon_w {
        return 0.0;
    }
    p.rounded_rect(Rect { w, ..rect }, s(4.0), theme.border, 1.0);
    p.rounded_rect(Rect::new(x + 1.0, y + 1.0, w - 2.0, h - 2.0), s(3.0), theme.background, 1.0);
    if let Some(icon) = icon {
        p.icon(Rect::new(x + s(6.0), y, icon_w, h), icon, s(12.0), theme.muted);
    }
    let text_y = y + ((h - p.line_height(style)) / 2.0).round();
    p.text(x + s(8.0) + icon_w, text_y, &shown, style);
    w
}

/// The last `max` characters of `text`, the first of them "…" when some
/// were left out.
fn keep_end(text: &str, max: usize) -> String {
    let count = text.chars().count();
    if count <= max {
        return text.to_owned();
    }
    let kept = max.saturating_sub(1);
    let lead = if max == 0 { "" } else { "…" };
    lead.chars().chain(text.chars().skip(count - kept)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_paths_keep_their_end() {
        assert_eq!(keep_end("~\\Desktop\\ñu", 20), "~\\Desktop\\ñu");
        assert_eq!(keep_end("~\\Desktop\\ñu", 4), "…\\ñu");
        assert_eq!(keep_end("abc", 0), "");
    }

    use lytra_ui_core::{CursorShape, CursorView, GridSize, Rgb};

    fn screen(rows: &[&str], cursor: (u16, u16), open_block_top: i32) -> ScreenSnapshot {
        let (fg, bg) = (Rgb::hex(0xffffff), Rgb::hex(0));
        let mut s = ScreenSnapshot::default();
        s.reset(GridSize { cols: 30, rows: 6 }, fg, bg);
        for (i, text) in rows.iter().enumerate() {
            s.write_str(0, i as u16, text, fg, bg);
        }
        s.cursor =
            Some(CursorView { col: cursor.0, row: cursor.1, shape: CursorShape::Beam, color: fg });
        s.blocks.push(BlockView {
            top: open_block_top,
            bottom: 5,
            status: BlockStatus::Open,
            duration_ms: None,
            header_rows: 1,
        });
        s
    }

    #[test]
    fn parses_headers() {
        let p = parse_header(r"~\Desktop\lytra-term git:(master)");
        assert_eq!(
            (p.path.as_str(), p.branch.as_deref()),
            (r"~\Desktop\lytra-term", Some("master"))
        );
        assert_eq!(parse_header("C:\\").branch, None);
    }

    #[test]
    fn waiting_prompt_is_hidden_and_detected() {
        let mut s = screen(&["out", "", r"~\x git:(main)", ""], (0, 3), 2);
        let view = prepare(&mut s, 4, None);
        let prompt = view.prompt.expect("at prompt");
        assert_eq!((prompt.path.as_str(), prompt.branch.as_deref()), (r"~\x", Some("main")));
        assert!(s.cursor.is_none());
        assert!(s.blocks.is_empty());
        assert_eq!(last_text_row(&s), 0, "header row was cleared");
        assert_eq!(view.shift, 0);
    }

    #[test]
    fn a_header_wrapped_in_a_narrow_pane_is_read_whole_and_hidden() {
        // 30 columns: the header takes two rows, the input line is the third.
        let long = r"~\Desktop\projects\lytra-terminal git:(master)";
        let (first, rest) = long.split_at(30);
        let mut s = screen(&["out", "", first, rest, ""], (0, 4), 2);
        s.blocks[0].header_rows = 2;
        let view = prepare(&mut s, 5, None);
        let prompt = view.prompt.expect("at prompt");
        assert_eq!(prompt.path, r"~\Desktop\projects\lytra-terminal");
        assert_eq!(prompt.branch.as_deref(), Some("master"));
        assert_eq!(last_text_row(&s), 0, "both header rows were cleared");

        // ConPTY repainted it as two lines: the terminal reports one row,
        // but the first fills the width and text follows.
        let mut s = screen(&["out", "", first, rest, ""], (0, 4), 2);
        let view = prepare(&mut s, 5, None);
        assert_eq!(
            view.prompt.map(|p| p.path),
            Some(r"~\Desktop\projects\lytra-terminal".to_owned())
        );
        assert_eq!(last_text_row(&s), 0);
    }

    #[test]
    fn hidden_cursor_at_the_prompt_still_counts() {
        let mut s = screen(&["out", "", r"~\x", ""], (0, 3), 2);
        s.cursor = None;
        assert!(prepare(&mut s, 4, None).prompt.is_some(), "console repainting");

        let mut s = screen(&["", r"~\x", "vim", ""], (0, 3), 1);
        s.cursor = None;
        assert!(prepare(&mut s, 4, None).prompt.is_none(), "a command is running");
    }

    #[test]
    fn running_command_keeps_the_terminal_as_is() {
        let mut s = screen(&["", r"~\x", "cargo build", "Compiling"], (9, 3), 1);
        let view = prepare(&mut s, 4, None);
        assert!(view.prompt.is_none());
        assert!(s.cursor.is_some());
        assert_eq!(view.shift, 0);
    }

    #[test]
    fn full_screen_scrolls_hidden_rows_under_the_box() {
        // 6 grid rows, 4 visible: header and input line go under the box.
        let mut s = screen(&["a", "b", "c", "", r"~\x", ""], (0, 5), 4);
        let view = prepare(&mut s, 4, None);
        assert!(view.prompt.is_some());
        assert_eq!(view.shift, 0, "rows 0..=2 hold the output and fit");

        let mut s = screen(&["a", "b", "c", "d", "e", ""], (0, 5), -10);
        let view = prepare(&mut s, 4, None);
        assert!(view.prompt.is_none(), "cursor is not under an open header");
        assert_eq!(view.shift, 2, "the cursor row must stay visible");
    }
}
