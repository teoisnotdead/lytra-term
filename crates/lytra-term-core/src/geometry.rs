/// Size of a surface in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PixelSize {
    pub width: u32,
    pub height: u32,
}

impl PixelSize {
    pub const fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }
}

/// An axis-aligned rectangle in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    /// A `w` x `h` rectangle centered inside this one.
    pub fn centered(&self, w: f32, h: f32) -> Self {
        Self::new(self.x + (self.w - w) / 2.0, self.y + (self.h - h) / 2.0, w, h)
    }
}

/// Size of one terminal cell in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CellSize {
    pub width: f32,
    pub height: f32,
}

/// Size of a terminal grid in cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GridSize {
    pub cols: u16,
    pub rows: u16,
}

impl GridSize {
    /// How many whole cells fit in `area`, never less than 1x1.
    pub fn fit(area_width: f32, area_height: f32, cell: CellSize) -> Self {
        let fit = |len: f32, cell_len: f32| {
            if cell_len <= 0.0 {
                return 1;
            }
            (len / cell_len).floor().clamp(1.0, f32::from(u16::MAX)) as u16
        };
        Self { cols: fit(area_width, cell.width), rows: fit(area_height, cell.height) }
    }

    pub fn cell_count(self) -> usize {
        usize::from(self.cols) * usize::from(self.rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_rounds_down_and_never_returns_zero() {
        let cell = CellSize { width: 10.0, height: 20.0 };
        assert_eq!(GridSize::fit(105.0, 41.0, cell), GridSize { cols: 10, rows: 2 });
        assert_eq!(GridSize::fit(0.0, 0.0, cell), GridSize { cols: 1, rows: 1 });
    }
}
