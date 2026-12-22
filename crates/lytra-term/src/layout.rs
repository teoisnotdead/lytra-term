//! Where a pane's terminal goes. Pure geometry, no state.

use lytra_term_core::{CellSize, GridSize, Rect};

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Layout {
    /// Top-left corner of the terminal grid.
    pub content_origin: [f32; 2],
    /// Size of the terminal grid (the shell's screen). It may have
    /// `overscan` rows more than `visible_rows`, hidden under the input box.
    pub grid: GridSize,
    /// Grid rows that fit above the input box.
    pub visible_rows: u16,
    pub cell: CellSize,
    /// The whole pane.
    pub pane: Rect,
    /// Terminal area: the pane above its input box.
    pub area: Rect,
    /// The input box at the bottom, if there is one.
    pub input: Option<Rect>,
}

/// What surrounds the terminal grid in a pane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    /// Space around the grid.
    pub padding: f32,
    /// Height of the input box (0: none).
    pub input_height: f32,
    /// Grid rows added under the input box.
    pub overscan: u16,
}

impl Frame {
    /// For a pane whose shell has no input box.
    pub fn without_box(self) -> Self {
        Self { input_height: 0.0, overscan: 0, ..self }
    }
}

impl Layout {
    /// Layout of a pane that covers `pane`.
    pub fn compute(pane: Rect, cell: CellSize, frame: Frame) -> Self {
        let Frame { padding, input_height, overscan } = frame;
        let content_origin = [pane.x + padding, pane.y + padding];
        let area = Rect { h: (pane.h - input_height).max(0.0), ..pane };
        // With an input box, the box itself provides the space below the grid.
        let bottom_padding = if input_height > 0.0 { 0.0 } else { padding };
        let fit = GridSize::fit(pane.w - 2.0 * padding, area.h - padding - bottom_padding, cell);
        let grid = GridSize { cols: fit.cols, rows: fit.rows + overscan };
        let input =
            (input_height > 0.0).then(|| Rect::new(pane.x, area.y + area.h, pane.w, input_height));
        Self { content_origin, grid, visible_rows: fit.rows, cell, pane, area, input }
    }

    /// The same pane while a program draws on the whole screen: the rows
    /// hidden under the input box show, and the box keeps what is left.
    ///
    /// The grid keeps its size on purpose. Resizing the shell each time such
    /// a program starts or ends loses lines: ConPTY and our terminal do not
    /// move the text of the normal screen the same way.
    pub fn full_screen(mut self) -> Self {
        let Some(input) = &mut self.input else { return self };
        let hidden = f32::from(self.grid.rows - self.visible_rows) * self.cell.height;
        let hidden = hidden.min(input.h);
        input.y += hidden;
        input.h -= hidden;
        self.area.h += hidden;
        self.visible_rows = self.grid.rows;
        self
    }

    /// Visible cell under a pixel position, clamped to the visible rows, plus
    /// whether the pointer is on the right half of the cell.
    pub fn cell_at(&self, x: f32, y: f32) -> (u16, u16, bool) {
        let rel_x = (x - self.content_origin[0]).max(0.0);
        let rel_y = (y - self.content_origin[1]).max(0.0);
        let col_f = rel_x / self.cell.width;
        let col = (col_f as u16).min(self.grid.cols.saturating_sub(1));
        let row = ((rel_y / self.cell.height) as u16).min(self.visible_rows.saturating_sub(1));
        (col, row, col_f.fract() >= 0.5)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CELL: CellSize = CellSize { width: 10.0, height: 20.0 };
    const PLAIN: Frame = Frame { padding: 8.0, input_height: 0.0, overscan: 0 };
    /// A 1000x600 window below a 40 px title bar.
    const PANE: Rect = Rect::new(0.0, 40.0, 1000.0, 560.0);

    #[test]
    fn grid_fits_inside_padding() {
        let l = Layout::compute(PANE, CELL, PLAIN);
        assert_eq!(l.content_origin, [8.0, 48.0]);
        // (1000 - 16) / 10 = 98.4 ; (560 - 16) / 20 = 27.2
        assert_eq!(l.grid, GridSize { cols: 98, rows: 27 });
        assert_eq!(l.input, None);
    }

    #[test]
    fn input_box_takes_the_bottom_and_adds_hidden_rows() {
        let frame = Frame { input_height: 100.0, overscan: 2, ..PLAIN };
        let l = Layout::compute(PANE, CELL, frame);
        // (560 - 100 - 8) / 20 = 22.6
        assert_eq!(l.visible_rows, 22);
        assert_eq!(l.grid.rows, 24);
        assert_eq!(l.input, Some(Rect::new(0.0, 500.0, 1000.0, 100.0)));
    }

    #[test]
    fn cell_at_clamps_and_reports_side() {
        let l = Layout::compute(PANE, CELL, PLAIN);
        assert_eq!(l.cell_at(8.0 + 16.0, 48.0 + 5.0), (1, 0, true));
        assert_eq!(l.cell_at(-50.0, -50.0), (0, 0, false));
        assert_eq!(l.cell_at(5000.0, 5000.0), (97, 26, false));
    }

    #[test]
    fn full_screen_programs_show_every_row_without_a_resize() {
        let frame = Frame { input_height: 100.0, overscan: 2, ..PLAIN };
        let normal = Layout::compute(PANE, CELL, frame);
        let full = normal.full_screen();
        assert_eq!(full.grid, normal.grid);
        assert_eq!(full.visible_rows, full.grid.rows);
        assert_eq!(full.input, Some(Rect::new(0.0, 540.0, 1000.0, 60.0)));
        assert_eq!(full.area.y + full.area.h, 540.0);
        // Without an input box nothing changes.
        let plain = Layout::compute(PANE, CELL, PLAIN);
        assert_eq!(plain.full_screen(), plain);
    }

    #[test]
    fn a_pane_on_the_right_starts_at_its_own_edge() {
        let pane = Rect::new(501.0, 40.0, 499.0, 560.0);
        let frame = Frame { input_height: 100.0, overscan: 2, ..PLAIN };
        let l = Layout::compute(pane, CELL, frame);
        assert_eq!(l.content_origin, [509.0, 48.0]);
        // (499 - 16) / 10 = 48.3
        assert_eq!(l.grid.cols, 48);
        assert_eq!(l.input, Some(Rect::new(501.0, 500.0, 499.0, 100.0)));
        assert_eq!(l.cell_at(509.0 + 25.0, 60.0), (2, 0, true));
    }
}
