//! Pieces that the windows of the Lytra apps are made of.
//!
//! They draw with a `Painter`, in the colors of a `Theme`, and leave to the
//! app what they mean: a [`dialog`] gives back the app's own answers.

pub mod blink;
pub mod dialog;
pub mod glyph;
pub mod icons;
pub mod ime;
pub mod notice;
pub mod text_field;
pub mod tooltip;
pub mod window;
