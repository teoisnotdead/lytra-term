//! Renderer.
//!
//! The app describes each frame through a [`Painter`] (rectangles, text,
//! icons and terminal grids). The painter lays text out and caches glyphs,
//! then one of two backends rasterizes the result:
//!
//! - **CPU** (default): software rasterization presented by the OS. Lowest
//!   memory use by far.
//! - **GPU**: wgpu, one instanced draw call per frame.
//!
//! The renderer does not depend on the windowing library (it accepts any
//! window handle) and does not know what a terminal is.

mod atlas;
mod cpu;
mod emoji;
mod font;
mod glyph_cache;
mod gpu;
mod painter;
mod renderer;

use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

pub use font::{FontError, FontKind, FontOptions, mono_families};
pub use painter::{Painter, TextStyle};
pub use renderer::{BackendKind, RenderError, Renderer};

/// A window the renderer can draw into (e.g. a `winit::window::Window`).
pub trait WindowTarget: HasWindowHandle + HasDisplayHandle + Send + Sync {}

impl<T: HasWindowHandle + HasDisplayHandle + Send + Sync> WindowTarget for T {}
