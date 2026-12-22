//! Resolution of terminal colors (named, 256-palette, truecolor) to RGB.

use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color, NamedColor, Rgb as VteRgb};
use lytra_term_config::Theme;
use lytra_term_core::Rgb;

/// How far "dim" (faint) text goes towards its background, dark or light.
const DIM: f32 = 0.34;

/// Levels of the 6x6x6 color cube used by palette entries 16..=231.
const CUBE_LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];

pub(crate) struct ColorResolver<'a> {
    theme: &'a Theme,
    /// Colors changed at runtime by the program (OSC 4/10/11).
    overrides: &'a Colors,
}

impl<'a> ColorResolver<'a> {
    pub(crate) fn new(theme: &'a Theme, overrides: &'a Colors) -> Self {
        Self { theme, overrides }
    }

    /// Final `(foreground, background)` of a cell, attributes applied.
    pub(crate) fn cell_colors(&self, cell: &Cell) -> (Rgb, Rgb) {
        let flags = cell.flags;

        // Bold text in one of the 8 base colors is shown in its bright
        // variant, like most terminals do.
        let fg_color = match cell.fg {
            Color::Named(named) if flags.contains(Flags::BOLD) && (named as usize) < 8 => {
                Color::Named(named.to_bright())
            }
            other => other,
        };

        let mut fg = self.resolve(fg_color);
        let mut bg = self.resolve(cell.bg);

        if flags.contains(Flags::DIM) {
            fg = fg.mix(bg, DIM);
        }
        if flags.contains(Flags::INVERSE) {
            std::mem::swap(&mut fg, &mut bg);
        }
        if flags.contains(Flags::HIDDEN) {
            fg = bg;
        }
        (fg, bg)
    }

    pub(crate) fn resolve(&self, color: Color) -> Rgb {
        match color {
            Color::Spec(rgb) => convert(rgb),
            Color::Indexed(index) => self.indexed(index),
            Color::Named(named) => self.named(named),
        }
    }

    fn named(&self, named: NamedColor) -> Rgb {
        if let Some(rgb) = self.overrides[named] {
            return convert(rgb);
        }
        let index = named as usize;
        if index < 16 {
            return self.theme.ansi(index);
        }
        let dim_base = NamedColor::DimBlack as usize;
        match named {
            NamedColor::Background => self.theme.background,
            NamedColor::Cursor => self.theme.accent,
            NamedColor::DimForeground => self.theme.foreground.mix(self.theme.background, DIM),
            NamedColor::DimBlack
            | NamedColor::DimRed
            | NamedColor::DimGreen
            | NamedColor::DimYellow
            | NamedColor::DimBlue
            | NamedColor::DimMagenta
            | NamedColor::DimCyan
            | NamedColor::DimWhite => {
                self.theme.ansi(index - dim_base).mix(self.theme.background, DIM)
            }
            _ => self.theme.foreground,
        }
    }

    fn indexed(&self, index: u8) -> Rgb {
        if let Some(rgb) = self.overrides[usize::from(index)] {
            return convert(rgb);
        }
        palette_256(self.theme, index)
    }
}

/// Standard xterm 256-color palette, with entries 0..16 taken from the theme.
pub(crate) fn palette_256(theme: &Theme, index: u8) -> Rgb {
    match index {
        0..=15 => theme.ansi(usize::from(index)),
        16..=231 => {
            let i = index - 16;
            let level = |n: u8| CUBE_LEVELS[usize::from(n)];
            Rgb::new(level(i / 36), level((i / 6) % 6), level(i % 6))
        }
        232..=255 => {
            let gray = 8 + 10 * (index - 232);
            Rgb::new(gray, gray, gray)
        }
    }
}

fn convert(rgb: VteRgb) -> Rgb {
    Rgb::new(rgb.r, rgb.g, rgb.b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cube_and_grayscale_match_xterm() {
        let theme = Theme::default();
        assert_eq!(palette_256(&theme, 16), Rgb::new(0, 0, 0));
        assert_eq!(palette_256(&theme, 196), Rgb::new(255, 0, 0));
        assert_eq!(palette_256(&theme, 231), Rgb::new(255, 255, 255));
        assert_eq!(palette_256(&theme, 232), Rgb::new(8, 8, 8));
        assert_eq!(palette_256(&theme, 255), Rgb::new(238, 238, 238));
    }

    #[test]
    fn base_colors_come_from_theme() {
        let theme = Theme::default();
        let overrides = Colors::default();
        let r = ColorResolver::new(&theme, &overrides);
        assert_eq!(r.resolve(Color::Named(NamedColor::Red)), theme.normal[1]);
        assert_eq!(r.resolve(Color::Indexed(9)), theme.bright[1]);
        assert_eq!(r.resolve(Color::Named(NamedColor::Background)), theme.background);
    }

    #[test]
    fn inverse_swaps_and_bold_brightens() {
        let theme = Theme::default();
        let overrides = Colors::default();
        let r = ColorResolver::new(&theme, &overrides);

        let cell = Cell { flags: Flags::INVERSE, ..Cell::default() };
        assert_eq!(r.cell_colors(&cell), (theme.background, theme.foreground));

        let bold =
            Cell { fg: Color::Named(NamedColor::Red), flags: Flags::BOLD, ..Cell::default() };
        assert_eq!(r.cell_colors(&bold).0, theme.bright[1]);
    }
}
