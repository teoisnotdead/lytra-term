//! A notice floating over the window.

use lytra_ui_core::Rect;
use lytra_ui_render::{FontKind, Painter, TextStyle};
use lytra_ui_theme::Theme;

const FONT_SIZE: f32 = 12.5;

/// Draws a notice at the top right of `area`: a bold `title`, such as
/// why the settings could not be used, and `detail`, clipped to fit.
pub fn paint(
    p: &mut Painter<'_>,
    theme: &Theme,
    area: Rect,
    scale: f32,
    title: &str,
    detail: &str,
) {
    let s = |v: f32| (v * scale).round();
    let title_style =
        TextStyle { font: FontKind::UiBold, size: s(FONT_SIZE), color: theme.foreground };
    let detail_style = TextStyle { font: FontKind::Ui, color: theme.muted, ..title_style };
    let (pad, gap, margin) = (s(12.0), s(8.0), s(12.0));

    let title_w = p.measure(title, title_style);
    let max_w = (area.w * 0.7).min(s(640.0));
    let detail_room = (max_w - 2.0 * pad - title_w - gap).max(0.0);
    let detail_w = p.measure(detail, detail_style).min(detail_room);
    let w = 2.0 * pad + title_w + gap + detail_w;
    let h = p.line_height(title_style) + s(16.0);
    let rect = Rect::new(area.x + area.w - w - margin, area.y + margin, w, h);
    if rect.x < area.x {
        return;
    }
    // A thin red border: the red box, then the inside over it.
    let border = s(1.0).max(1.0);
    p.rounded_rect(rect, s(6.0), theme.danger, 1.0);
    let inside =
        Rect::new(rect.x + border, rect.y + border, rect.w - 2.0 * border, rect.h - 2.0 * border);
    p.rounded_rect(inside, s(6.0) - border, theme.error_background, 1.0);

    let y = rect.y + ((h - p.line_height(title_style)) / 2.0).round();
    let x = rect.x + pad;
    p.text(x, y, title, title_style);
    p.text_clipped(x + title_w + gap, y, detail, detail_style, detail_room);
}
