//! Shared domain types for the Lytra apps.
//!
//! This crate is the bottom of the dependency graph: it must stay free of
//! platform, GPU and terminal-emulation dependencies so every other crate can
//! use it. The terminal layer *produces* a [`ScreenSnapshot`] and the render
//! layer *consumes* it, which keeps both sides independent of each other.

mod color;
mod geometry;
mod screen;

pub use color::Rgb;
pub use geometry::{CellSize, GridSize, PixelSize, Rect};
pub use screen::{
    BlockStatus, BlockView, CellStyle, CellView, CursorShape, CursorView, ScreenSnapshot,
};

/// Identifier of a terminal session (one shell process).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SessionId(pub u64);
