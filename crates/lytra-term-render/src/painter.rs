//! Backend-independent drawing API.
//!
//! The app describes a frame through a [`Painter`] (rectangles, text, cell
//! grids). The painter turns that into a flat list of [`DrawCmd`]s that the
//! CPU or GPU backend then rasterizes. Text layout and glyph caching happen
//! here, once, for both backends.

use lytra_term_core::{CellSize, CellStyle, CursorShape, Rect, Rgb, ScreenSnapshot};

use crate::font::{CellMetrics, FontKind, FontSystem, GlyphKey};
use crate::glyph_cache::{GlyphCache, GlyphId};

/// One primitive, in physical pixels.
#[derive(Debug, Clone, Copy)]
pub(crate) enum DrawCmd {
    Rect { x: f32, y: f32, w: f32, h: f32, color: Rgb, alpha: f32, radius: f32 },
    Glyph { x: f32, y: f32, id: GlyphId, color: Rgb },
}

/// How a piece of interface text looks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextStyle {
    pub font: FontKind,
    /// Size in physical pixels.
    pub size: f32,
    pub color: Rgb,
}

#[derive(Debug)]
pub struct Painter<'a> {
    pub(crate) fonts: &'a mut FontSystem,
    pub(crate) cache: &'a mut GlyphCache,
    pub(crate) cmds: &'a mut Vec<DrawCmd>,
}

impl Painter<'_> {
    /// Size of one terminal cell.
    pub fn cell_size(&self) -> CellSize {
        let m = self.fonts.metrics();
        CellSize { width: m.width, height: m.height }
    }

    /// Whether an icon font is available (otherwise draw text fallbacks).
    pub fn has_icons(&self) -> bool {
        self.fonts.has_icons()
    }

    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Rgb) {
        self.rounded_rect(Rect::new(x, y, w, h), 0.0, color, 1.0);
    }

    /// A rectangle with rounded corners and/or transparency.
    pub fn rounded_rect(&mut self, rect: Rect, radius: f32, color: Rgb, alpha: f32) {
        let Rect { x, y, w, h } = rect;
        if w > 0.0 && h > 0.0 && alpha > 0.0 {
            self.cmds.push(DrawCmd::Rect { x, y, w, h, color, alpha, radius });
        }
    }

    /// Height of a line of text in `style`.
    pub fn line_height(&self, style: TextStyle) -> f32 {
        let (ascent, descent) = self.fonts.line_metrics(style.font, style.size);
        (ascent - descent).ceil()
    }

    /// Width of `text` in `style`.
    pub fn measure(&mut self, text: &str, style: TextStyle) -> f32 {
        text.chars().map(|ch| self.fonts.advance(style.font, ch, style.size)).sum()
    }

    /// Draws `text` with its line box starting at `(x, y)`. Returns its width.
    pub fn text(&mut self, x: f32, y: f32, text: &str, style: TextStyle) -> f32 {
        self.text_clipped(x, y, text, style, f32::INFINITY)
    }

    /// Like [`Painter::text`], but ends with "…" instead of exceeding
    /// `max_width`.
    pub fn text_clipped(
        &mut self,
        x: f32,
        y: f32,
        text: &str,
        style: TextStyle,
        max_width: f32,
    ) -> f32 {
        let (ascent, _) = self.fonts.line_metrics(style.font, style.size);
        let baseline = (y + ascent).round();
        let ellipsis_width = self.fonts.advance(style.font, '…', style.size);
        let fits = self.measure(text, style) <= max_width;

        let mut pen = x;
        for ch in text.chars() {
            let advance = self.fonts.advance(style.font, ch, style.size);
            if !fits && pen + advance + ellipsis_width > x + max_width {
                self.glyph(pen, baseline, '…', style);
                return pen + ellipsis_width - x;
            }
            self.glyph(pen, baseline, ch, style);
            pen += advance;
        }
        pen - x
    }

    /// Draws a single icon, its visible pixels centered in `bounds`.
    pub fn icon(&mut self, bounds: Rect, icon: char, size: f32, color: Rgb) {
        let key = GlyphKey::new(FontKind::Icon, icon, size);
        let Some(id) = self.cache.get(key, self.fonts) else { return };
        let glyph = self.cache.glyph(id);
        let at = bounds.centered(glyph.width as f32, glyph.height as f32);
        self.cmds.push(DrawCmd::Glyph { x: at.x.round(), y: at.y.round(), id, color });
    }

    fn glyph(&mut self, pen_x: f32, baseline: f32, ch: char, style: TextStyle) {
        if ch == ' ' {
            return;
        }
        let key = GlyphKey::new(style.font, ch, style.size);
        if let Some(id) = self.cache.get(key, self.fonts) {
            let glyph = self.cache.glyph(id);
            let x = pen_x.round() + glyph.left as f32;
            let y = baseline + glyph.top as f32;
            self.cmds.push(DrawCmd::Glyph { x, y, id, color: style.color });
        }
    }

    /// Draws `screen` with its row `first_row` at `origin`; rows above it are
    /// skipped (scrolled out of view).
    pub fn grid(&mut self, origin: [f32; 2], screen: &ScreenSnapshot, first_row: u16) {
        let m = self.fonts.metrics();
        let [ox, oy] = origin;
        let cell_origin = |col: u16, row: u16| {
            (ox + f32::from(col) * m.width, oy + f32::from(row - first_row) * m.height)
        };

        // Backgrounds first, then the cursor, then text on top.
        let cells = || screen.iter_positioned().filter(move |(_, row, _)| *row >= first_row);
        for (col, row, cell) in cells() {
            if cell.bg != screen.background {
                let (x, y) = cell_origin(col, row);
                let cells = if cell.style.contains(CellStyle::WIDE) { 2.0 } else { 1.0 };
                self.rect(x, y, m.width * cells, m.height, cell.bg);
            }
        }
        if let Some(cursor) = screen.cursor.filter(|c| c.row >= first_row) {
            let (x, y) = cell_origin(cursor.col, cursor.row);
            self.cursor(x, y, cursor.shape, cursor.color, m);
        }

        let block_cursor =
            screen.cursor.filter(|c| c.shape == CursorShape::Block).map(|c| (c.col, c.row));
        let px = self.fonts.mono_px();
        for (col, row, cell) in cells() {
            let (x, y) = cell_origin(col, row);
            // Text under a block cursor takes the cell background color.
            let fg = if block_cursor == Some((col, row)) { cell.bg } else { cell.fg };

            if cell.style.contains(CellStyle::UNDERLINE) {
                self.rect(x, y + m.baseline + m.stroke, m.width, m.stroke, fg);
            }
            if cell.style.contains(CellStyle::STRIKEOUT) {
                self.rect(x, y + (m.baseline * 0.65).round(), m.width, m.stroke, fg);
            }
            if cell.ch == ' ' || cell.ch == '\0' {
                continue;
            }
            let font = if cell.style.contains(CellStyle::BOLD) {
                FontKind::MonoBold
            } else {
                FontKind::Mono
            };
            self.glyph(x, y + m.baseline, cell.ch, TextStyle { font, size: px, color: fg });
        }
    }

    fn cursor(&mut self, x: f32, y: f32, shape: CursorShape, color: Rgb, m: CellMetrics) {
        let t = (m.stroke * 2.0).max(2.0);
        match shape {
            CursorShape::Block => self.rect(x, y, m.width, m.height, color),
            CursorShape::Beam => self.rect(x, y, t, m.height, color),
            CursorShape::Underline => self.rect(x, y + m.height - t, m.width, t, color),
            CursorShape::HollowBlock => {
                let s = m.stroke;
                self.rect(x, y, m.width, s, color);
                self.rect(x, y + m.height - s, m.width, s, color);
                self.rect(x, y, s, m.height, color);
                self.rect(x + m.width - s, y, s, m.height, color);
            }
        }
    }
}
