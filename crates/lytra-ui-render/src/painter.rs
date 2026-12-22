//! Backend-independent drawing API.
//!
//! The app describes a frame through a [`Painter`] (rectangles, text, cell
//! grids). The painter turns that into a flat list of [`DrawCmd`]s that the
//! CPU or GPU backend then rasterizes. Text layout and glyph caching happen
//! here, once, for both backends.

use lytra_ui_core::{CellSize, CellStyle, CursorShape, Rect, Rgb, ScreenSnapshot};

use crate::emoji::EMOJI_VARIANT;
use crate::font::{CellMetrics, FontKind, FontSystem, GlyphKey};
use crate::glyph_cache::{GlyphCache, GlyphId};

/// One primitive, in physical pixels.
#[derive(Debug, Clone, Copy)]
pub(crate) enum DrawCmd {
    /// With `base` it is part of the window's background: it takes the place
    /// of what is under it, as see-through as the rest of the background.
    Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        color: Rgb,
        alpha: f32,
        radius: f32,
        base: bool,
    },
    Glyph {
        x: f32,
        y: f32,
        id: GlyphId,
        color: Rgb,
    },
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
    /// The color of the window's background.
    pub(crate) background: Rgb,
}

/// A part of a cell: left, top, right and bottom, from 0 to 1.
type CellPart = [f32; 4];

/// The shape of a block element (U+2580 to U+259F) and its opacity. They are
/// drawn as rectangles that fill the cell: the font's glyphs are shorter than
/// a row and leave gaps in pictures made of them.
fn block_element(ch: char) -> Option<([Option<CellPart>; 4], f32)> {
    let one = |part: CellPart| ([Some(part), None, None, None], 1.0);
    let code = u32::from(ch);
    let eighths = |n: u32| n as f32 / 8.0;
    Some(match code {
        0x2580 => one([0.0, 0.0, 1.0, 0.5]),
        0x2581..=0x2588 => one([0.0, 1.0 - eighths(code - 0x2580), 1.0, 1.0]),
        0x2589..=0x258f => one([0.0, 0.0, eighths(0x2590 - code), 1.0]),
        0x2590 => one([0.5, 0.0, 1.0, 1.0]),
        0x2591..=0x2593 => (one([0.0, 0.0, 1.0, 1.0]).0, (code - 0x2590) as f32 * 0.25),
        0x2594 => one([0.0, 0.0, 1.0, 0.125]),
        0x2595 => one([0.875, 0.0, 1.0, 1.0]),
        0x2596..=0x259f => {
            // Which quarters are filled: top left, top right, bottom left,
            // bottom right.
            const QUARTERS: [[bool; 4]; 10] = {
                const X: bool = true;
                const O: bool = false;
                [
                    [O, O, X, O], // ▖
                    [O, O, O, X], // ▗
                    [X, O, O, O], // ▘
                    [X, O, X, X], // ▙
                    [X, O, O, X], // ▚
                    [X, X, X, O], // ▛
                    [X, X, O, X], // ▜
                    [O, X, O, O], // ▝
                    [O, X, X, O], // ▞
                    [O, X, X, X], // ▟
                ]
            };
            let [tl, tr, bl, br] = QUARTERS[(code - 0x2596) as usize];
            let parts = [
                tl.then_some([0.0, 0.0, 0.5, 0.5]),
                tr.then_some([0.5, 0.0, 1.0, 0.5]),
                bl.then_some([0.0, 0.5, 0.5, 1.0]),
                br.then_some([0.5, 0.5, 1.0, 1.0]),
            ];
            (parts, 1.0)
        }
        _ => return None,
    })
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

    /// A rectangle with rounded corners and/or transparency. One in the color
    /// of the window's background is part of it: the desktop shows through
    /// there too, when it does in the rest.
    pub fn rounded_rect(&mut self, rect: Rect, radius: f32, color: Rgb, alpha: f32) {
        self.push_rect(rect, radius, color, alpha, color == self.background);
    }

    /// A part of the window's background in another color, as see-through as
    /// the rest.
    pub fn backdrop(&mut self, rect: Rect, color: Rgb) {
        self.push_rect(rect, 0.0, color, 1.0, true);
    }

    /// A rectangle nothing shows through, even in the background's color.
    pub fn solid_rect(&mut self, rect: Rect, radius: f32, color: Rgb) {
        self.push_rect(rect, radius, color, 1.0, false);
    }

    fn push_rect(&mut self, rect: Rect, radius: f32, color: Rgb, alpha: f32, base: bool) {
        let Rect { x, y, w, h } = rect;
        if w > 0.0 && h > 0.0 && alpha > 0.0 {
            self.cmds.push(DrawCmd::Rect { x, y, w, h, color, alpha, radius, base });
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
        let mut chars = text.chars().peekable();
        while let Some(ch) = chars.next() {
            let variant = chars.peek() == Some(&EMOJI_VARIANT);
            let advance = self.fonts.advance(style.font, ch, style.size);
            if !fits && pen + advance + ellipsis_width > x + max_width {
                self.glyph(pen, baseline, '…', false, style);
                return pen + ellipsis_width - x;
            }
            self.glyph(pen, baseline, ch, variant, style);
            pen += advance;
        }
        pen - x
    }

    /// Draws each character at its column, `cell_w` wide, like the terminal
    /// grid does: the font's own advance is a fraction off, which adds up
    /// along a line.
    pub fn text_in_columns(
        &mut self,
        x: f32,
        y: f32,
        chars: impl IntoIterator<Item = (usize, char)>,
        style: TextStyle,
        cell_w: f32,
    ) {
        let (ascent, _) = self.fonts.line_metrics(style.font, style.size);
        let baseline = (y + ascent).round();
        let chars: Vec<(usize, char)> = chars.into_iter().collect();
        for (i, &(column, ch)) in chars.iter().enumerate() {
            let after = |n: usize| chars.get(i + n).map(|(_, ch)| *ch);
            let variant = after(1) == Some(EMOJI_VARIANT);
            let mut style = style;
            // The mark takes no column here: the emoji has one, and the next
            // when it is empty.
            if self.fonts.in_color(ch, variant) && variant && !matches!(after(2), None | Some(' '))
            {
                style.size /= 2.0;
            }
            self.glyph(x + column as f32 * cell_w, baseline, ch, variant, style);
        }
    }

    /// Draws a single icon, its visible pixels centered in `bounds`.
    pub fn icon(&mut self, bounds: Rect, icon: char, size: f32, color: Rgb) {
        let key = GlyphKey::new(FontKind::Icon, icon, size);
        let Some(id) = self.cache.get(key, self.fonts) else { return };
        let glyph = self.cache.glyph(id);
        let at = bounds.centered(glyph.width as f32, glyph.height as f32);
        self.cmds.push(DrawCmd::Glyph { x: at.x.round(), y: at.y.round(), id, color });
    }

    /// `variant`: [`EMOJI_VARIANT`] comes after `ch`.
    fn glyph(&mut self, pen_x: f32, baseline: f32, ch: char, variant: bool, style: TextStyle) {
        if matches!(ch, ' ' | EMOJI_VARIANT | '\u{fe0e}' | '\u{200d}') {
            return;
        }
        let in_color = self.fonts.in_color(ch, variant);
        let font = if in_color { FontKind::Emoji } else { self.fonts.shared(style.font) };
        let key = GlyphKey::new(font, ch, style.size);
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
            if let Some((parts, alpha)) = block_element(cell.ch) {
                for [x0, y0, x1, y1] in parts.into_iter().flatten() {
                    // Edges on whole pixels, so neighbors touch with no seam.
                    let (left, right) = ((x + x0 * m.width).round(), (x + x1 * m.width).round());
                    let (top, bottom) = ((y + y0 * m.height).round(), (y + y1 * m.height).round());
                    let rect = Rect::new(left, top, right - left, bottom - top);
                    self.rounded_rect(rect, 0.0, fg, alpha);
                }
                continue;
            }
            let font = if cell.style.contains(CellStyle::BOLD) {
                FontKind::MonoBold
            } else {
                FontKind::Mono
            };
            let variant = cell.style.contains(CellStyle::EMOJI);
            let wide = cell.style.contains(CellStyle::WIDE);
            let mut size = px;
            // An emoji in one column takes the next one too when it is empty.
            if variant && !wide && self.fonts.in_color(cell.ch, variant) {
                let next = screen.get(col + 1, row);
                if !next.is_some_and(|next| matches!(next.ch, ' ' | '\0')) {
                    size /= 2.0;
                }
            }
            self.glyph(x, y + m.baseline, cell.ch, variant, TextStyle { font, size, color: fg });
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Share of the cell that `ch` fills.
    fn filled(ch: char) -> Option<f32> {
        let (parts, alpha) = block_element(ch)?;
        Some(parts.iter().flatten().map(|[l, t, r, b]| (r - l) * (b - t)).sum::<f32>() * alpha)
    }

    #[test]
    fn block_elements_fill_their_share_of_the_cell() {
        for (ch, share) in [
            ('▀', 0.5),
            ('▁', 0.125),
            ('▄', 0.5),
            ('█', 1.0),
            ('▉', 0.875),
            ('▏', 0.125),
            ('▐', 0.5),
            ('░', 0.25),
            ('▓', 0.75),
            ('▛', 0.75),
            ('▝', 0.25),
        ] {
            assert_eq!(filled(ch), Some(share), "{ch}");
        }
        assert_eq!(filled('─'), None);
        assert_eq!(filled('■'), None);
    }
}
