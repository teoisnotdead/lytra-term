//! Icons drawn from boxes, with a stroke thicker than the icon font's: the
//! sidebar's folders, files and Markdown files, and the title bar's sidebar
//! button. Each is laid out on a 16-unit grid scaled to its `rect`, and
//! needs the color behind it (`bg`) to hollow its shapes out.

use lytra_term_core::{Rect, Rgb};
use lytra_term_render::{FontKind, Painter, TextStyle};

/// Stroke width, in grid units.
const STROKE: f32 = 1.5;

/// The 16-unit grid of `rect`, centered: `at(x, y, w, h)` in units.
struct Grid {
    x: f32,
    y: f32,
    u: f32,
}

impl Grid {
    fn new(rect: Rect, size: f32) -> Self {
        let u = size / 16.0;
        Self {
            x: (rect.x + (rect.w - size) / 2.0).round(),
            y: (rect.y + (rect.h - size) / 2.0).round(),
            u,
        }
    }

    fn at(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::new(self.x + x * self.u, self.y + y * self.u, w * self.u, h * self.u)
    }

    fn stroke(&self) -> f32 {
        (STROKE * self.u).max(1.0)
    }
}

/// The outline of a rounded box: the box in `color`, its inside in `bg`.
pub fn outline(p: &mut Painter<'_>, rect: Rect, radius: f32, stroke: f32, color: Rgb, bg: Rgb) {
    p.rounded_rect(rect, radius, color, 1.0);
    let inside =
        Rect::new(rect.x + stroke, rect.y + stroke, rect.w - 2.0 * stroke, rect.h - 2.0 * stroke);
    p.rounded_rect(inside, (radius - stroke).max(0.5), bg, 1.0);
}

/// A folder: a tab on top, then the body over it.
pub fn folder(p: &mut Painter<'_>, rect: Rect, size: f32, color: Rgb, bg: Rgb) {
    let g = Grid::new(rect, size);
    let stroke = g.stroke();
    outline(p, g.at(1.0, 2.5, 6.5, 4.0), 1.5 * g.u, stroke, color, bg);
    outline(p, g.at(1.0, 4.5, 14.0, 9.5), 2.0 * g.u, stroke, color, bg);
}

/// A page with its top right corner folded.
pub fn file(p: &mut Painter<'_>, rect: Rect, size: f32, color: Rgb, bg: Rgb) {
    let g = Grid::new(rect, size);
    let stroke = g.stroke();
    let (left, top, right, bottom) = (3.0, 1.0, 13.5, 15.0);
    let fold = 4.0;
    outline(p, g.at(left, top, right - left, bottom - top), 2.0 * g.u, stroke, color, bg);
    // The corner cleared, then the diagonal and the fold's two edges
    // (strokes run along the middle of the outline's edges).
    let half = STROKE / 2.0;
    let corner = g.at(right - fold, top - 0.5, fold + 0.5, fold + 0.5);
    p.rect(corner.x, corner.y, corner.w, corner.h, bg);
    let (fx, fy) = (right - fold, top + fold);
    line(p, &g, (fx, top + half), (right - half, fy), color);
    line(p, &g, (fx, top + half), (fx, fy), color);
    line(p, &g, (fx, fy), (right - half, fy), color);
}

/// A Markdown file: "M↓" in a rounded box, like Warp's.
pub fn markdown(p: &mut Painter<'_>, rect: Rect, size: f32, color: Rgb, bg: Rgb) {
    let g = Grid::new(rect, size);
    let stroke = g.stroke();
    let badge = g.at(0.0, 2.5, 16.0, 11.0);
    outline(p, badge, 2.0 * g.u, stroke, color, bg);
    // The M, then the arrow drawn as strokes.
    let style = TextStyle { font: FontKind::UiBold, size: (8.5 * g.u).round(), color };
    let m_box = g.at(1.5, 2.5, 7.5, 11.0);
    let at = m_box.centered(p.measure("M", style), p.line_height(style));
    p.text(at.x.round(), at.y.round(), "M", style);
    line(p, &g, (11.5, 5.5), (11.5, 10.5), color);
    line(p, &g, (9.5, 8.5), (11.5, 10.5), color);
    line(p, &g, (11.5, 10.5), (13.5, 8.5), color);
}

/// The icon of the file at `path`.
pub fn for_file(
    p: &mut Painter<'_>,
    path: &std::path::Path,
    rect: Rect,
    size: f32,
    color: Rgb,
    bg: Rgb,
) {
    if is_markdown(path) {
        markdown(p, rect, size, color, bg);
    } else {
        file(p, rect, size, color, bg);
    }
}

/// A magnifying glass.
pub fn search(p: &mut Painter<'_>, rect: Rect, size: f32, color: Rgb, bg: Rgb) {
    let g = Grid::new(rect, size);
    line(p, &g, (10.0, 10.0), (14.0, 14.0), color);
    outline(p, g.at(1.5, 1.5, 10.5, 10.5), 5.25 * g.u, g.stroke(), color, bg);
}

/// The sidebar button: a window with its left part split off.
pub fn sidebar(p: &mut Painter<'_>, rect: Rect, size: f32, color: Rgb, bg: Rgb) {
    let g = Grid::new(rect, size);
    let stroke = g.stroke();
    let frame = g.at(1.0, 2.0, 14.0, 12.0);
    outline(p, frame, 2.5 * g.u, stroke, color, bg);
    let bar = g.at(5.5, 2.0, 0.0, 12.0);
    p.rect(bar.x, bar.y, stroke, bar.h, color);
}

/// Whether `path` is a Markdown file (it gets its own icon).
pub fn is_markdown(path: &std::path::Path) -> bool {
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase());
    matches!(ext.as_deref(), Some("md" | "markdown" | "mdx"))
}
/// A stroke from `(x0, y0)` to `(x1, y1)`, in grid units: a row of round
/// dots close enough to read as one smooth line, at any angle.
fn line(p: &mut Painter<'_>, g: &Grid, from: (f32, f32), to: (f32, f32), color: Rgb) {
    let stroke = g.stroke();
    let (x0, y0) = (g.x + from.0 * g.u, g.y + from.1 * g.u);
    let (x1, y1) = (g.x + to.0 * g.u, g.y + to.1 * g.u);
    let length = ((x1 - x0).powi(2) + (y1 - y0).powi(2)).sqrt();
    let steps = (length / (stroke * 0.3)).ceil().max(1.0) as usize;
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let (x, y) = (x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
        let dot = Rect::new(x - stroke / 2.0, y - stroke / 2.0, stroke, stroke);
        p.rounded_rect(dot, stroke / 2.0, color, 1.0);
    }
}

/// A chevron pointing right, or down when `open`.
pub fn chevron(p: &mut Painter<'_>, rect: Rect, size: f32, open: bool, color: Rgb) {
    let g = Grid::new(rect, size);
    if open {
        line(p, &g, (4.5, 6.0), (8.0, 9.5), color);
        line(p, &g, (8.0, 9.5), (11.5, 6.0), color);
    } else {
        line(p, &g, (6.0, 4.5), (9.5, 8.0), color);
        line(p, &g, (9.5, 8.0), (6.0, 11.5), color);
    }
}

/// A pencil, its tip at the bottom left.
pub fn pencil(p: &mut Painter<'_>, rect: Rect, size: f32, color: Rgb) {
    let g = Grid::new(rect, size);
    let corners = [(2.5, 13.5), (3.3, 9.9), (10.6, 2.6), (13.4, 5.4), (6.1, 12.7), (2.5, 13.5)];
    for ends in corners.windows(2) {
        line(p, &g, ends[0], ends[1], color);
    }
    line(p, &g, (8.6, 4.6), (11.4, 7.4), color);
}

/// An arrow going back around: a setting returns to its default.
pub fn reset(p: &mut Painter<'_>, rect: Rect, size: f32, color: Rgb) {
    let g = Grid::new(rect, size);
    // From the left, under and over to the top left, in short lines.
    let at = |i: i32| {
        let angle = (180.0 - 318.0 * i as f32 / 20.0).to_radians();
        (8.0 + 6.0 * angle.cos(), 8.0 + 6.0 * angle.sin())
    };
    for i in 0..20 {
        line(p, &g, at(i), at(i + 1), color);
    }
    line(p, &g, at(20), (2.0, 5.5), color);
    line(p, &g, (2.0, 2.0), (2.0, 5.5), color);
    line(p, &g, (2.0, 5.5), (5.5, 5.5), color);
}

/// An arrow pointing up, or down when not `up`: for key hints.
pub fn arrow(p: &mut Painter<'_>, rect: Rect, size: f32, up: bool, color: Rgb) {
    let g = Grid::new(rect, size);
    let (tip, tail) = if up { (3.5, 12.5) } else { (12.5, 3.5) };
    let head = if up { tip + 4.0 } else { tip - 4.0 };
    line(p, &g, (8.0, tip), (8.0, tail), color);
    line(p, &g, (4.0, head), (8.0, tip), color);
    line(p, &g, (8.0, tip), (12.0, head), color);
}
