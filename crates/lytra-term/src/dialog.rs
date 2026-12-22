//! A modal question in the middle of the window, such as "Save changes?"
//! before closing a file or "Close tab?" while a program still runs.
//!
//! An icon in a soft circle beside the title, the message under it, and
//! the buttons in a row on a darker strip at the bottom, the main one at
//! the right. Layout and hit testing use fixed sizes, so they are pure and
//! unit-tested; only [`Dialog::paint`] draws.

use lytra_term_config::Theme;
use lytra_term_core::Rect;
use lytra_term_render::{FontKind, Painter, TextStyle};
use winit::keyboard::{Key, ModifiersState, NamedKey};

use crate::chrome::{self, Icon};

/// Sizes in logical pixels (multiplied by the display scale).
const WIDTH: f32 = 420.0;
const PAD: f32 = 22.0;
const BADGE: f32 = 36.0;
const BADGE_GAP: f32 = 16.0;
const TITLE_LINE: f32 = 22.0;
const TITLE_GAP: f32 = 6.0;
const LINE: f32 = 19.0;
const FOOTER: f32 = 60.0;
const BUTTON_WIDTH: f32 = 100.0;
const BUTTON_HEIGHT: f32 = 32.0;
const BUTTON_SPACING: f32 = 8.0;
const RADIUS: f32 = 12.0;
const BUTTON_RADIUS: f32 = 7.0;
const TITLE_SIZE: f32 = 15.0;
const TEXT_SIZE: f32 = 12.5;
const ICON_SIZE: f32 = 15.0;
/// How much the window behind darkens.
const SCRIM: f32 = 0.6;

/// A floppy disk, for unsaved changes.
pub const ICON_SAVE: Icon = Icon { glyph: '\u{E74E}', fallback: '!' };
/// A command prompt, for programs still running.
pub const ICON_RUNNING: Icon = Icon { glyph: '\u{E756}', fallback: '>' };

/// An arrow going back, for settings that return to their defaults.
pub const ICON_RESET: Icon = Icon { glyph: '\u{E7A7}', fallback: '!' };

/// What the person picked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// Save the files, then go on closing.
    Save,
    /// Close without saving.
    Discard,
    /// Close although programs still run.
    Close,
    /// Put the settings back to their defaults.
    Reset,
    /// Leave everything as it is.
    Cancel,
}

/// One line of the message: plain (muted) or emphasized (a file name, a
/// command).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub text: String,
    pub strong: bool,
}

impl Line {
    pub fn plain(text: impl Into<String>) -> Self {
        Self { text: text.into(), strong: false }
    }

    pub fn strong(text: impl Into<String>) -> Self {
        Self { text: text.into(), strong: true }
    }
}

#[derive(Debug)]
pub struct Dialog {
    icon: Icon,
    title: String,
    lines: Vec<Line>,
    /// The first is the main one, drawn at the right.
    buttons: Vec<(Choice, &'static str)>,
    /// Enter presses it.
    focus: usize,
    hover: Option<usize>,
    pressed: Option<usize>,
}

/// Where the parts of a dialog go.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub panel: Rect,
    /// In the order of the buttons, so right to left on screen.
    pub buttons: Vec<Rect>,
}

impl Dialog {
    pub fn new(
        icon: Icon,
        title: impl Into<String>,
        lines: Vec<Line>,
        buttons: Vec<(Choice, &'static str)>,
    ) -> Self {
        Self { icon, title: title.into(), lines, buttons, focus: 0, hover: None, pressed: None }
    }

    /// Centered in `area` (the whole window).
    pub fn layout(&self, area: Rect, scale: f32) -> Layout {
        let s = |v: f32| (v * scale).round();
        let w = s(WIDTH).min(area.w - s(32.0)).max(s(200.0));
        let text_h = s(TITLE_LINE) + s(TITLE_GAP) + self.lines.len() as f32 * s(LINE);
        let h = s(PAD) + text_h.max(s(BADGE)) + s(PAD) + s(FOOTER);
        let panel = Rect::new(
            (area.x + (area.w - w) / 2.0).round(),
            (area.y + (area.h - h) / 2.0).round(),
            w,
            h,
        );
        let y = panel.y + panel.h - s(FOOTER) + ((s(FOOTER) - s(BUTTON_HEIGHT)) / 2.0).round();
        let mut right = panel.x + panel.w - s(PAD);
        let buttons = self
            .buttons
            .iter()
            .map(|_| {
                let rect = Rect::new(right - s(BUTTON_WIDTH), y, s(BUTTON_WIDTH), s(BUTTON_HEIGHT));
                right -= s(BUTTON_WIDTH) + s(BUTTON_SPACING);
                rect
            })
            .collect();
        Layout { panel, buttons }
    }

    fn button_at(layout: &Layout, x: f32, y: f32) -> Option<usize> {
        layout.buttons.iter().position(|b| b.contains(x, y))
    }

    /// The pointer moved. Returns whether the look changed.
    pub fn set_hover(&mut self, layout: &Layout, x: f32, y: f32) -> bool {
        let hover = Self::button_at(layout, x, y);
        let changed = hover != self.hover;
        self.hover = hover;
        changed
    }

    pub fn press(&mut self, layout: &Layout, x: f32, y: f32) {
        self.pressed = Self::button_at(layout, x, y);
        if let Some(index) = self.pressed {
            self.focus = index;
        }
    }

    /// The button acts when let go over the one pressed.
    pub fn release(&mut self, layout: &Layout, x: f32, y: f32) -> Option<Choice> {
        let pressed = self.pressed.take()?;
        (Self::button_at(layout, x, y) == Some(pressed)).then(|| self.buttons[pressed].0)
    }

    /// Enter presses the focused button and Escape cancels; Tab and the
    /// arrows move the focus (the buttons run right to left).
    pub fn key(&mut self, key: &Key, mods: ModifiersState) -> Option<Choice> {
        let count = self.buttons.len();
        let Key::Named(named) = key else { return None };
        match named {
            NamedKey::Enter | NamedKey::Space => return Some(self.buttons[self.focus].0),
            NamedKey::Escape => return Some(Choice::Cancel),
            NamedKey::Tab if mods.shift_key() => self.focus = (self.focus + 1) % count,
            NamedKey::Tab => self.focus = (self.focus + count - 1) % count,
            NamedKey::ArrowLeft => self.focus = (self.focus + 1).min(count - 1),
            NamedKey::ArrowRight => self.focus = self.focus.saturating_sub(1),
            _ => {}
        }
        None
    }

    pub fn paint(&self, p: &mut Painter<'_>, theme: &Theme, area: Rect, scale: f32) {
        let s = |v: f32| (v * scale).round();
        let layout = self.layout(area, scale);
        let panel = layout.panel;
        let black = Default::default();
        let light = theme.is_light();

        // The window behind steps back.
        p.rounded_rect(area, 0.0, theme.background.mix(black, 0.5), SCRIM);
        // A soft shadow: a few wider, fainter boxes, a bit lower.
        for i in 1..=5 {
            let grow = s(i as f32 * 3.0);
            let shadow = Rect::new(
                panel.x - grow,
                panel.y - grow + s(8.0),
                panel.w + 2.0 * grow,
                panel.h + 2.0 * grow,
            );
            p.rounded_rect(shadow, s(RADIUS) + grow, black, if light { 0.03 } else { 0.08 });
        }
        // A thin border: the border box, then the inside over it.
        let border = s(1.0).max(1.0);
        p.rounded_rect(panel, s(RADIUS), theme.border.mix(theme.foreground, 0.15), 1.0);
        let inside = Rect::new(
            panel.x + border,
            panel.y + border,
            panel.w - 2.0 * border,
            panel.h - 2.0 * border,
        );
        let fill = theme.background.mix(theme.surface, 0.8);
        p.rounded_rect(inside, s(RADIUS) - border, fill, 1.0);
        // The footer: darker, square at the top, rounded at the bottom (a
        // rounded box with its top corners covered).
        let footer_fill = theme.background.mix(black, if light { 0.13 } else { 0.25 });
        let footer_y = panel.y + panel.h - s(FOOTER);
        let footer = Rect::new(inside.x, footer_y, inside.w, inside.y + inside.h - footer_y);
        p.rounded_rect(footer, s(RADIUS) - border, footer_fill, 1.0);
        p.rect(footer.x, footer.y, footer.w, s(RADIUS), footer_fill);
        p.rect(footer.x, footer.y, footer.w, border, theme.border);

        // The icon in a circle tinted with the accent.
        let top = panel.y + s(PAD);
        let badge = Rect::new(panel.x + s(PAD), top, s(BADGE), s(BADGE));
        p.rounded_rect(badge, s(BADGE) / 2.0, theme.accent, 0.16);
        chrome::button_icon(p, badge, self.icon, s(ICON_SIZE), theme.accent);

        let x = badge.x + badge.w + s(BADGE_GAP);
        let room = panel.x + panel.w - s(PAD) - x;
        let title =
            TextStyle { font: FontKind::UiBold, size: s(TITLE_SIZE), color: theme.foreground };
        let mut y = top;
        let title_y = y + ((s(TITLE_LINE) - p.line_height(title)) / 2.0).round();
        p.text_clipped(x, title_y, &self.title, title, room);
        y += s(TITLE_LINE) + s(TITLE_GAP);

        let text = TextStyle { font: FontKind::Ui, size: s(TEXT_SIZE), color: theme.muted };
        for line in &self.lines {
            let style =
                if line.strong { TextStyle { color: theme.foreground, ..text } } else { text };
            let line_y = y + ((s(LINE) - p.line_height(style)) / 2.0).round();
            p.text_clipped(x, line_y, &line.text, style, room);
            y += s(LINE);
        }

        let label =
            TextStyle { font: FontKind::UiBold, size: s(TEXT_SIZE), color: theme.foreground };
        for (i, ((_, name), rect)) in self.buttons.iter().zip(&layout.buttons).enumerate() {
            let main = i == 0;
            let (mut back, color) = if main {
                (theme.accent, theme.background)
            } else {
                (footer_fill.mix(theme.foreground, 0.08), theme.foreground)
            };
            if self.hover == Some(i) {
                back = back.mix(theme.foreground, 0.12);
            }
            if i == self.focus {
                // A ring around the button Enter presses.
                let ring = s(2.0).max(2.0);
                let outer = Rect::new(
                    rect.x - ring,
                    rect.y - ring,
                    rect.w + 2.0 * ring,
                    rect.h + 2.0 * ring,
                );
                p.rounded_rect(outer, s(BUTTON_RADIUS) + ring, theme.accent, 0.45);
            }
            p.rounded_rect(*rect, s(BUTTON_RADIUS), back, 1.0);
            let style = TextStyle { color, ..label };
            let w = p.measure(name, style).min(rect.w - s(8.0));
            let at = rect.centered(w, p.line_height(style));
            p.text_clipped(at.x, at.y, name, style, rect.w - s(8.0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn save_dialog() -> Dialog {
        Dialog::new(
            ICON_SAVE,
            "Save changes?",
            vec![Line::strong("a.rs"), Line::plain("They will be lost.")],
            vec![
                (Choice::Save, "Save"),
                (Choice::Discard, "Don't save"),
                (Choice::Cancel, "Cancel"),
            ],
        )
    }

    #[test]
    fn centered_with_the_main_button_at_the_right() {
        let dialog = save_dialog();
        let area = Rect::new(0.0, 0.0, 1000.0, 800.0);
        let l = dialog.layout(area, 1.0);
        assert_eq!(l.panel.w, WIDTH);
        assert_eq!(l.panel.x, 290.0);
        assert!((l.panel.y + l.panel.h / 2.0 - 400.0).abs() <= 1.0);
        assert_eq!(l.buttons.len(), 3);
        assert_eq!(l.buttons[0].x + BUTTON_WIDTH, l.panel.x + l.panel.w - PAD);
        assert_eq!(l.buttons[0].x - l.buttons[1].x, BUTTON_WIDTH + BUTTON_SPACING);
        assert!(l.buttons[2].y > l.panel.y + l.panel.h - FOOTER, "in the footer");
    }

    #[test]
    fn clicks_act_on_release_over_the_same_button() {
        let mut dialog = save_dialog();
        let l = dialog.layout(Rect::new(0.0, 0.0, 1000.0, 800.0), 1.0);
        let (b0, b1) = (l.buttons[0], l.buttons[1]);
        dialog.press(&l, b1.x + 5.0, b1.y + 5.0);
        assert_eq!(dialog.release(&l, b1.x + 5.0, b1.y + 5.0), Some(Choice::Discard));
        dialog.press(&l, b1.x + 5.0, b1.y + 5.0);
        assert_eq!(dialog.release(&l, b0.x + 5.0, b0.y + 5.0), None, "moved off");
        dialog.press(&l, 1.0, 1.0);
        assert_eq!(dialog.release(&l, 1.0, 1.0), None, "outside does nothing");
    }

    #[test]
    fn keys_move_the_focus_and_answer() {
        let mut dialog = save_dialog();
        let none = ModifiersState::empty();
        let named = |k| Key::Named(k);
        assert_eq!(dialog.key(&named(NamedKey::ArrowLeft), none), None);
        assert_eq!(dialog.key(&named(NamedKey::Enter), none), Some(Choice::Discard));
        dialog.key(&named(NamedKey::ArrowRight), none);
        dialog.key(&named(NamedKey::Tab), none);
        assert_eq!(dialog.key(&named(NamedKey::Enter), none), Some(Choice::Cancel), "Tab wraps");
        assert_eq!(dialog.key(&named(NamedKey::Escape), none), Some(Choice::Cancel));
    }
}
