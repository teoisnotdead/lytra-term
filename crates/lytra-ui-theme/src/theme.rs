use lytra_ui_core::Rgb;
use serde::{Deserialize, Serialize};

/// Color theme: terminal colors plus the window chrome.
///
/// In the config, `preset` names a theme (a file in the `themes` folder or a
/// built-in one) and any color given next to it replaces that one color.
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

    /// Whether the background is light, for shadows and shades, which are
    /// softer on one.
    pub fn is_light(&self) -> bool {
        let Rgb { r, g, b } = self.background;
        u32::from(r) + u32::from(g) + u32::from(b) > 3 * 128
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

/// Whose theme files they are: what the comments in them call it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Owner {
    /// "Lytra Term".
    pub app: &'static str,
    /// What shows the new colors when a file is saved: "la terminal".
    pub window: &'static str,
}

/// Names of the built-in themes.
pub const BUILTIN_THEMES: [&str; 4] = ["dark", "lytra", "light", "ember"];

impl Theme {
    /// The built-in theme called `name`.
    pub fn builtin(name: &str) -> Option<Self> {
        match name {
            "dark" => Some(Self::default()),
            "lytra" => Some(Self::lytra()),
            "light" => Some(Self::light()),
            "ember" => Some(Self::ember()),
            _ => None,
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

    /// Dark text on a near-white background. "White" and the bright colors
    /// are dark enough to be read on it: programs print text in them.
    fn light() -> Self {
        Self {
            foreground: Rgb::hex(0x24272e),
            background: Rgb::hex(0xfafafa),
            accent: Rgb::hex(0x0b7fab),
            selection: Rgb::hex(0xc5e2ef),
            muted: Rgb::hex(0x666c78),
            border: Rgb::hex(0xdcdee3),
            surface: Rgb::hex(0xe8eaee),
            danger: Rgb::hex(0xc42b1c),
            error_background: Rgb::hex(0xfbe9e7),
            normal: [
                Rgb::hex(0x3b404a),
                Rgb::hex(0xc0362c),
                Rgb::hex(0x2f7d32),
                Rgb::hex(0x8f6400),
                Rgb::hex(0x1f63c4),
                Rgb::hex(0x9a3aa8),
                Rgb::hex(0x0b7285),
                Rgb::hex(0x5f6672),
            ],
            bright: [
                Rgb::hex(0x737a87),
                Rgb::hex(0xd0453a),
                Rgb::hex(0x37863a),
                Rgb::hex(0x9c6d00),
                Rgb::hex(0x2f74d8),
                Rgb::hex(0xad4dbb),
                Rgb::hex(0x0f7f94),
                Rgb::hex(0x3a3f49),
            ],
        }
    }

    /// Warm browns with an orange accent.
    fn ember() -> Self {
        Self {
            foreground: Rgb::hex(0xece0d1),
            background: Rgb::hex(0x1a1512),
            accent: Rgb::hex(0xf0974a),
            // The orange at a quarter over the background.
            selection: Rgb::hex(0x503620),
            muted: Rgb::hex(0xa3917f),
            border: Rgb::hex(0x382e27),
            surface: Rgb::hex(0x2c231d),
            danger: Rgb::hex(0xc42b1c),
            // The red at an eighth over the background.
            error_background: Rgb::hex(0x34201c),
            normal: [
                Rgb::hex(0x6b5c50),
                Rgb::hex(0xe8705f),
                Rgb::hex(0xa9b665),
                Rgb::hex(0xe5b567),
                Rgb::hex(0x7fa8b8),
                Rgb::hex(0xd3869b),
                Rgb::hex(0x8ebf9f),
                Rgb::hex(0xd9cbb8),
            ],
            bright: [
                Rgb::hex(0x8f7f72),
                Rgb::hex(0xf29a8c),
                Rgb::hex(0xc5d08a),
                Rgb::hex(0xf2cd8f),
                Rgb::hex(0xa3c6d4),
                Rgb::hex(0xe5a9ba),
                Rgb::hex(0xb0d6bd),
                Rgb::hex(0xfff6ea),
            ],
        }
    }

    /// The theme as a theme file (`themes/<name>.toml`), with comments that
    /// explain how to use it. Lines are short: they are read in the panel
    /// next to a terminal.
    pub fn to_theme_file(&self, name: &str, owner: Owner) -> String {
        let Owner { app, window } = owner;
        let hint = if BUILTIN_THEMES.contains(&name) {
            format!(
                "\
# Para hacer tu propio tema, pulsa \"New theme\" en los
# ajustes, o copia este archivo con otro nombre.
# Si lo borras, \"{name}\" vuelve a sus colores de fábrica."
            )
        } else {
            "\
# El tema se llama como este archivo. Si le cambias el
# nombre, vuelve a elegirlo en los ajustes. Para
# quitarlo, elige otro y borra el archivo."
                .to_owned()
        };
        let list = |colors: &[Rgb; 8]| -> String {
            let names = ["negro", "rojo", "verde", "amarillo", "azul", "magenta", "cian", "blanco"];
            colors.iter().zip(names).map(|(c, name)| format!("  \"{c}\",  # {name}\n")).collect()
        };
        format!(
            "\
# Tema \"{name}\" de {app}.
#
# Cambia los colores y guarda: {window} se actualiza
# sola.
#
{hint}
#
# Un tema puede partir de otro con `preset = \"...\"` y
# tener solo los colores que cambian. Un color escrito
# en [theme] de config.toml manda sobre el de aquí.

foreground = \"{}\"        # texto
background = \"{}\"        # fondo
accent = \"{}\"            # cursor y resaltados
selection = \"{}\"         # texto seleccionado
muted = \"{}\"             # texto secundario
border = \"{}\"            # líneas separadoras
surface = \"{}\"           # pestaña activa, botones
danger = \"{}\"            # botón de cerrar
error_background = \"{}\"  # comandos que fallan

# Los colores que usan los programas.
normal = [
{}]

# Los mismos, brillantes: también para la negrita.
bright = [
{}]
",
            self.foreground,
            self.background,
            self.accent,
            self.selection,
            self.muted,
            self.border,
            self.surface,
            self.danger,
            self.error_background,
            list(&self.normal),
            list(&self.bright),
        )
    }
}

/// A theme as written in the config's `[theme]` or in a theme file: the
/// theme it starts from plus single colors that replace that theme's.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ThemeFile {
    pub preset: Option<String>,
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

impl ThemeFile {
    /// `base` with this file's colors on top.
    pub fn apply(&self, mut theme: Theme) -> Theme {
        let set = |slot: &mut Rgb, value: Option<Rgb>| {
            if let Some(value) = value {
                *slot = value;
            }
        };
        set(&mut theme.foreground, self.foreground);
        set(&mut theme.background, self.background);
        set(&mut theme.accent, self.accent);
        set(&mut theme.selection, self.selection);
        set(&mut theme.muted, self.muted);
        set(&mut theme.border, self.border);
        set(&mut theme.surface, self.surface);
        set(&mut theme.danger, self.danger);
        set(&mut theme.error_background, self.error_background);
        if let Some(normal) = self.normal {
            theme.normal = normal;
        }
        if let Some(bright) = self.bright {
            theme.bright = bright;
        }
        theme
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG's contrast between two colors, from 1 to 21.
    fn contrast(a: Rgb, b: Rgb) -> f32 {
        let luminance = |c: Rgb| {
            let [r, g, b] = [c.r, c.g, c.b].map(|v| {
                let v = f32::from(v) / 255.0;
                if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            });
            0.2126 * r + 0.7152 * g + 0.0722 * b
        };
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn text_can_be_read_in_every_built_in_theme() {
        for name in BUILTIN_THEMES {
            let theme = Theme::builtin(name).expect("built in");
            // "Black" is left out: it is a background, or meant to be faint.
            let ansi = (1..16).filter(|i| i % 8 != 0).map(|i| theme.ansi(i));
            for color in ansi.chain([theme.foreground, theme.muted, theme.accent]) {
                for back in [theme.background, theme.error_background] {
                    let contrast = contrast(color, back);
                    assert!(contrast >= 3.5, "{name}: {color} on {back} is {contrast:.1}");
                }
            }
            assert!(contrast(theme.foreground, theme.selection) >= 4.5, "{name}: selected text");
        }
    }
}
