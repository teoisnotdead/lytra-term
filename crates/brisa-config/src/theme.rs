use brisa_core::Rgb;
use serde::{Deserialize, Serialize};

/// Color theme: terminal colors plus the window chrome.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Theme {
    pub foreground: Rgb,
    pub background: Rgb,
    /// Cursor, focus rings and highlights.
    pub accent: Rgb,
    /// Background of the selected text.
    pub selection: Rgb,
    /// Secondary text (inactive tabs, hints).
    pub muted: Rgb,
    /// Separator lines.
    pub border: Rgb,
    /// Hovered buttons and the active tab.
    pub surface: Rgb,
    /// Hover color of the window's close button.
    pub danger: Rgb,
    /// Background of command blocks that failed (their left edge uses ANSI
    /// red).
    pub error_background: Rgb,
    /// ANSI colors 0-7.
    pub normal: [Rgb; 8],
    /// ANSI colors 8-15.
    pub bright: [Rgb; 8],
}

impl Theme {
    /// ANSI color `index` in `0..16`.
    pub fn ansi(&self, index: usize) -> Rgb {
        match index {
            0..=7 => self.normal[index],
            8..=15 => self.bright[index - 8],
            _ => self.foreground,
        }
    }
}

impl Default for Theme {
    /// Near-black dark theme.
    fn default() -> Self {
        Self {
            foreground: Rgb::hex(0xe8e8e8),
            background: Rgb::hex(0x050505),
            accent: Rgb::hex(0x19aad8),
            selection: Rgb::hex(0x1f3d4d),
            muted: Rgb::hex(0x8c8c8c),
            border: Rgb::hex(0x1e1e1e),
            surface: Rgb::hex(0x1e1e1e),
            danger: Rgb::hex(0xc42b1c),
            error_background: Rgb::hex(0x1e1110),
            normal: [
                Rgb::hex(0x616161),
                Rgb::hex(0xff8272),
                Rgb::hex(0xb4fa72),
                Rgb::hex(0xfefdc2),
                Rgb::hex(0xa5d5fe),
                Rgb::hex(0xff8ffd),
                Rgb::hex(0xd0d1fe),
                Rgb::hex(0xf1f1f1),
            ],
            bright: [
                Rgb::hex(0x8e8e8e),
                Rgb::hex(0xffc4bd),
                Rgb::hex(0xd6fcb9),
                Rgb::hex(0xfefdd5),
                Rgb::hex(0xc1e3fe),
                Rgb::hex(0xffb1fe),
                Rgb::hex(0xe5e6fe),
                Rgb::hex(0xfeffff),
            ],
        }
    }
}
