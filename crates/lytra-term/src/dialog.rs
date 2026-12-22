//! The questions the app asks before doing something, and their answers.

use lytra_ui_widgets::glyph::Icon;

pub use lytra_ui_widgets::dialog::{ICON_SAVE, Layout, Line};

pub type Dialog = lytra_ui_widgets::dialog::Dialog<Choice>;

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
