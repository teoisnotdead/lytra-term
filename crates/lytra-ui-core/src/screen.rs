use bitflags::bitflags;

use crate::{GridSize, Rgb};

bitflags! {
    /// Visual attributes of a cell, already resolved for rendering.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
    pub struct CellStyle: u8 {
        const BOLD = 1 << 0;
        const ITALIC = 1 << 1;
        const UNDERLINE = 1 << 2;
        const STRIKEOUT = 1 << 3;
        /// First half of a double-width character (CJK, emoji).
        const WIDE = 1 << 4;
        /// A character that can be text or an emoji, asked for as an emoji.
        const EMOJI = 1 << 5;
    }
}

/// One cell, with colors already resolved against the theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellView {
    pub ch: char,
    pub fg: Rgb,
    pub bg: Rgb,
    pub style: CellStyle,
}

impl CellView {
    pub const fn blank(fg: Rgb, bg: Rgb) -> Self {
        Self { ch: ' ', fg, bg, style: CellStyle::empty() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CursorShape {
    #[default]
    Block,
    HollowBlock,
    Beam,
    Underline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CursorView {
    pub col: u16,
    pub row: u16,
    pub shape: CursorShape,
    pub color: Rgb,
}

/// How a command block ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockStatus {
    /// Still running, or the prompt waiting for a command.
    Open,
    /// Nothing ran (empty line, Ctrl+C).
    Empty,
    Succeeded,
    Failed,
}

/// A command block (header, command and its output), in viewport rows.
/// `top` is the header row; rows may lie outside the viewport (negative or
/// past the last row) when the block is only partly visible.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockView {
    pub top: i32,
    /// Last row of the block, inclusive.
    pub bottom: i32,
    pub status: BlockStatus,
    pub duration_ms: Option<u64>,
    /// Rows the header takes: more than 1 when it wraps (a narrow pane).
    /// The command line starts right below them.
    pub header_rows: u16,
}

/// Renderer-agnostic picture of a grid of cells.
///
/// It is reused between frames (see [`ScreenSnapshot::reset`]) so drawing a
/// frame does not allocate once the buffer has grown to the window size.
#[derive(Debug, Clone, Default)]
pub struct ScreenSnapshot {
    size: GridSize,
    cells: Vec<CellView>,
    pub cursor: Option<CursorView>,
    /// Column and row where the program writes, also while it hides the
    /// cursor: text being composed with an input method goes there.
    pub caret: Option<(u16, u16)>,
    /// Color used to clear the area around and behind the grid.
    pub background: Rgb,
    /// Command blocks touching the viewport, top to bottom. Empty when the
    /// shell has no integration.
    pub blocks: Vec<BlockView>,
}

impl ScreenSnapshot {
    /// Resizes and fills the snapshot with blank cells.
    pub fn reset(&mut self, size: GridSize, fg: Rgb, bg: Rgb) {
        self.size = size;
        self.background = bg;
        self.cursor = None;
        self.caret = None;
        self.blocks.clear();
        self.cells.clear();
        self.cells.resize(size.cell_count(), CellView::blank(fg, bg));
    }

    pub fn size(&self) -> GridSize {
        self.size
    }

    pub fn cells(&self) -> &[CellView] {
        &self.cells
    }

    /// True when no cell shows a character (e.g. the shell has not printed
    /// anything yet).
    pub fn is_blank(&self) -> bool {
        self.cells.iter().all(|cell| cell.ch == ' ' || cell.ch == '\0')
    }

    pub fn get(&self, col: u16, row: u16) -> Option<&CellView> {
        self.cells.get(self.index(col, row)?)
    }

    pub fn get_mut(&mut self, col: u16, row: u16) -> Option<&mut CellView> {
        let index = self.index(col, row)?;
        self.cells.get_mut(index)
    }

    fn index(&self, col: u16, row: u16) -> Option<usize> {
        let inside = col < self.size.cols && row < self.size.rows;
        inside.then(|| usize::from(row) * usize::from(self.size.cols) + usize::from(col))
    }

    /// Writes `text` starting at `(col, row)`, clipping at the right edge.
    /// Returns the column after the last written character.
    pub fn write_str(&mut self, col: u16, row: u16, text: &str, fg: Rgb, bg: Rgb) -> u16 {
        let mut col = col;
        for ch in text.chars() {
            let Some(cell) = self.get_mut(col, row) else {
                break;
            };
            *cell = CellView { ch, fg, bg, style: CellStyle::empty() };
            col += 1;
        }
        col
    }

    /// Iterates cells together with their `(col, row)` position.
    pub fn iter_positioned(&self) -> impl Iterator<Item = (u16, u16, &CellView)> {
        let cols = usize::from(self.size.cols.max(1));
        self.cells
            .iter()
            .enumerate()
            .map(move |(i, cell)| ((i % cols) as u16, (i / cols) as u16, cell))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_str_clips_at_right_edge() {
        let mut s = ScreenSnapshot::default();
        let (fg, bg) = (Rgb::hex(0xffffff), Rgb::hex(0));
        s.reset(GridSize { cols: 4, rows: 1 }, fg, bg);
        let end = s.write_str(2, 0, "abc", fg, bg);
        assert_eq!(end, 4);
        let text: String = s.cells().iter().map(|c| c.ch).collect();
        assert_eq!(text, "  ab");
    }

    #[test]
    fn is_blank_until_something_is_written() {
        let mut s = ScreenSnapshot::default();
        let (fg, bg) = (Rgb::hex(0xffffff), Rgb::hex(0));
        s.reset(GridSize { cols: 3, rows: 1 }, fg, bg);
        assert!(s.is_blank());
        s.write_str(1, 0, "x", fg, bg);
        assert!(!s.is_blank());
    }

    #[test]
    fn iter_positioned_reports_coordinates() {
        let mut s = ScreenSnapshot::default();
        s.reset(GridSize { cols: 2, rows: 2 }, Rgb::default(), Rgb::default());
        let last = s.iter_positioned().last().map(|(c, r, _)| (c, r));
        assert_eq!(last, Some((1, 1)));
    }
}
