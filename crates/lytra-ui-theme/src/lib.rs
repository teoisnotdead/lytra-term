//! Color themes of the Lytra apps.
//!
//! A [`Theme`] has every color an app draws with. Some are built in and the
//! rest are files, one theme each, in a folder that the app chooses (see
//! [`folder`]). In an app's settings a theme is a [`ThemeFile`] too: the name
//! of one plus the colors that replace its own.

mod file;
pub mod folder;
mod theme;

pub use file::{FileError, line_of, parse_toml};
pub use theme::{BUILTIN_THEMES, Owner, Theme, ThemeFile};

#[derive(Debug, thiserror::Error)]
pub enum ThemeError {
    #[error(transparent)]
    File(#[from] FileError),
    #[error("there is no theme called \"{name}\" (nor a file {name}.toml in the themes folder)")]
    Unknown { name: String },
    #[error("the themes starting from \"{name}\" go round in a loop")]
    Loop { name: String },
}

impl ThemeError {
    /// One line for a notice in the window.
    pub fn summary(&self) -> String {
        match self {
            Self::File(err) => err.summary(),
            Self::Unknown { .. } | Self::Loop { .. } => self.to_string(),
        }
    }
}
