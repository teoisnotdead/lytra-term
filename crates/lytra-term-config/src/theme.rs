use lytra_term_core::Rgb;
use serde::{Deserialize, Deserializer, Serialize};

/// Color theme: terminal colors plus the window chrome.
///
/// In the config, `preset` picks a built-in theme and any color given next
/// to it replaces that one color (see [`ThemeFile`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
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

/// A built-in theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Preset {
    /// Near-black, like Warp's.
    #[default]
    Dark,
    /// The colors of Lytra (lytra.app, Lytra TV): blue-gray dark background
    /// and violet accent.
    Lytra,
}

impl Theme {
    pub fn preset(preset: Preset) -> Self {
        match preset {
            Preset::Dark => Self::default(),
            Preset::Lytra => Self::lytra(),
        }
    }

    /// Lytra's palette: background, text, borders and status colors are
    /// those of Lytra TV; the accent is the brand violet.
    fn lytra() -> Self {
        Self {
            foreground: Rgb::hex(0xe6e8ee),
            background: Rgb::hex(0x0f1115),
            accent: Rgb::hex(0xa78bfa),
            // The violet at a quarter over the background.
            selection: Rgb::hex(0x352f4e),
            muted: Rgb::hex(0x8b93a7),
            border: Rgb::hex(0x262b37),
            surface: Rgb::hex(0x1d212b),
            danger: Rgb::hex(0xc42b1c),
            // Lytra's red at an eighth over the background.
            error_background: Rgb::hex(0x2a1e22),
            normal: [
                Rgb::hex(0x4a5163),
                Rgb::hex(0xf08282),
                Rgb::hex(0x78d296),
                Rgb::hex(0xf0b45a),
                Rgb::hex(0x7fb2f0),
                Rgb::hex(0xa78bfa),
                Rgb::hex(0x6fd3d9),
                Rgb::hex(0xc9ceda),
            ],
            bright: [
                Rgb::hex(0x6b7386),
                Rgb::hex(0xf5a3a3),
                Rgb::hex(0x9be2b1),
                Rgb::hex(0xf5c982),
                Rgb::hex(0xa5c8f5),
                Rgb::hex(0xc4b1fc),
                Rgb::hex(0x94e2e6),
                Rgb::hex(0xffffff),
            ],
        }
    }
}

/// `[theme]` as written in the config: a preset plus single colors that
/// replace the preset's.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ThemeFile {
    preset: Preset,
    foreground: Option<Rgb>,
    background: Option<Rgb>,
    accent: Option<Rgb>,
    selection: Option<Rgb>,
    muted: Option<Rgb>,
    border: Option<Rgb>,
    surface: Option<Rgb>,
    danger: Option<Rgb>,
    error_background: Option<Rgb>,
    normal: Option<[Rgb; 8]>,
    bright: Option<[Rgb; 8]>,
}

impl<'de> Deserialize<'de> for Theme {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let file = ThemeFile::deserialize(deserializer)?;
        let mut theme = Theme::preset(file.preset);
        let set = |slot: &mut Rgb, value: Option<Rgb>| {
            if let Some(value) = value {
                *slot = value;
            }
        };
        set(&mut theme.foreground, file.foreground);
        set(&mut theme.background, file.background);
        set(&mut theme.accent, file.accent);
        set(&mut theme.selection, file.selection);
        set(&mut theme.muted, file.muted);
        set(&mut theme.border, file.border);
        set(&mut theme.surface, file.surface);
        set(&mut theme.danger, file.danger);
        set(&mut theme.error_background, file.error_background);
        if let Some(normal) = file.normal {
            theme.normal = normal;
        }
        if let Some(bright) = file.bright {
            theme.bright = bright;
        }
        Ok(theme)
    }
}
