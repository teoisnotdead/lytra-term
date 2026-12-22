//! Icons from the system's icon font. The ones drawn by us are in
//! [`icons`](crate::icons).

use lytra_ui_core::{Rect, Rgb};
use lytra_ui_render::{FontKind, Painter, TextStyle};

/// An icon: its code point in Segoe Fluent Icons / MDL2 Assets, and a text
/// character drawn instead where that font is missing (Linux, macOS).
#[derive(Debug, Clone, Copy)]
pub struct Icon {
    pub glyph: char,
    pub fallback: char,
}

/// The X that closes something.
pub const ICON_CLOSE: Icon = Icon { glyph: '\u{E8BB}', fallback: '×' };

/// Draws `icon` centered in `rect`.
pub fn paint(p: &mut Painter<'_>, rect: Rect, icon: Icon, size: f32, color: Rgb) {
    if p.has_icons() {
        p.icon(rect, icon.glyph, size, color);
        return;
    }
    let text = icon.fallback.to_string();
    let style = TextStyle { font: FontKind::Ui, size: size * 1.6, color };
    let at = rect.centered(p.measure(&text, style), p.line_height(style));
    p.text(at.x, at.y, &text, style);
}
