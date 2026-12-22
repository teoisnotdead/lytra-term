//! Terminal sessions.
//!
//! A [`Session`] owns one shell process running behind a pseudo-terminal
//! (ConPTY on Windows, a Unix PTY elsewhere) plus the VT state machine that
//! turns its output into a grid of cells. The emulation itself is delegated
//! to `alacritty_terminal`; this crate wraps it behind a small API so the
//! rest of the app never touches it directly and it can be swapped later.
//!
//! Sessions report what happens to them (new output, title changes, exit)
//! through the [`SessionObserver`] port, which the UI layer implements.

mod color;
mod find;
mod input;
mod integration;
mod link;
mod session;
mod shell;

pub use find::{TextMatch, TextPoint};
pub use input::{
    InputMode, Key, Modifiers, MouseEvent, MouseReport, NamedKey, encode_key, encode_mouse,
    encode_paste,
};
pub use session::{
    GridPoint, Link, Session, SessionError, SessionEvent, SessionObserver, SpawnOptions,
};
pub use shell::{InstalledShell, ShellCommand, Syntax, default_shell, installed_shells};
