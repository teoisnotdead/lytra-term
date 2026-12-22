//! Software backend: rasterizes draw commands into a CPU pixel buffer and
//! hands it to the OS (GDI on Windows) through `softbuffer`.
//!
//! This is the default backend: measured at ~9 MB of memory versus 60-90 MB
//! for the GPU path (most of which is the graphics driver), at a similar CPU
//! cost once frames are capped to the display refresh rate.

use std::num::NonZeroU32;
use std::sync::Arc;

use lytra_term_core::{PixelSize, Rgb};

use crate::WindowTarget;
use crate::font::Pixels;
use crate::glyph_cache::GlyphCache;
use crate::painter::DrawCmd;

type Target = Arc<dyn WindowTarget>;

/// Stored as text: `SoftBufferError` is not `Send + Sync`, which callers
/// (e.g. `anyhow`) need.
#[derive(Debug, thiserror::Error)]
#[error("software rendering is unavailable: {0}")]
pub struct CpuError(String);

impl From<softbuffer::SoftBufferError> for CpuError {
    fn from(err: softbuffer::SoftBufferError) -> Self {
        Self(err.to_string())
    }
}

pub(crate) struct CpuBackend {
    surface: softbuffer::Surface<Target, Target>,
    size: PixelSize,
}

impl std::fmt::Debug for CpuBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CpuBackend").field("size", &self.size).finish()
    }
}

impl CpuBackend {
    pub(crate) fn new(window: Target, size: PixelSize) -> Result<Self, CpuError> {
        let context = softbuffer::Context::new(Arc::clone(&window))?;
        let surface = softbuffer::Surface::new(&context, window)?;
        let mut backend = Self { surface, size: PixelSize::default() };
        backend.resize(size)?;
        Ok(backend)
    }

    pub(crate) fn resize(&mut self, size: PixelSize) -> Result<(), CpuError> {
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return Ok(()); // Minimized.
        };
        self.surface.resize(w, h)?;
        self.size = size;
        Ok(())
    }

    pub(crate) fn draw(&mut self, clear: Rgb, cmds: &[DrawCmd], cache: &GlyphCache) {
        if self.size.width == 0 || self.size.height == 0 {
            return;
        }
        let mut buffer = match self.surface.buffer_mut() {
            Ok(buffer) => buffer,
            Err(err) => {
                log::warn!("software buffer unavailable: {err}");
                return;
            }
        };
        let mut canvas = Canvas {
            pixels: &mut buffer,
            width: self.size.width as usize,
            height: self.size.height as usize,
        };
        canvas.pixels.fill(pack(clear));

        for cmd in cmds {
            match *cmd {
                DrawCmd::Rect { x, y, w, h, color, alpha, radius } => {
                    canvas.rect(x, y, w, h, color, alpha, radius);
                }
                DrawCmd::Glyph { x, y, id, color } => {
                    let glyph = cache.glyph(id);
                    let (w, h) = (glyph.width as usize, glyph.height as usize);
                    match &glyph.pixels {
                        Pixels::Coverage(all) => {
                            canvas.glyph(x as i32, y as i32, w, h, |gx, gy| {
                                (color, all[gy * w + gx])
                            });
                        }
                        Pixels::Color(all) => {
                            canvas.glyph(x as i32, y as i32, w, h, |gx, gy| {
                                let [r, g, b, a] =
                                    [0, 1, 2, 3].map(|plane| all[(gy * 4 + plane) * w + gx]);
                                (Rgb::new(r, g, b), a)
                            });
                        }
                    }
                }
            }
        }

        if let Err(err) = buffer.present() {
            log::warn!("could not present frame: {err}");
        }
    }
}

/// `0x00RRGGBB`, the pixel format softbuffer expects.
fn pack(c: Rgb) -> u32 {
    (u32::from(c.r) << 16) | (u32::from(c.g) << 8) | u32::from(c.b)
}

/// Blends `src` over `dst` with coverage `a` in `0..=255`.
fn blend(dst: u32, src: Rgb, a: u32) -> u32 {
    let mix = |d: u32, s: u8| (d * (255 - a) + u32::from(s) * a + 127) / 255;
    let r = mix((dst >> 16) & 0xff, src.r);
    let g = mix((dst >> 8) & 0xff, src.g);
    let b = mix(dst & 0xff, src.b);
    (r << 16) | (g << 8) | b
}

struct Canvas<'a> {
    pixels: &'a mut [u32],
    width: usize,
    height: usize,
}

impl Canvas<'_> {
    #[allow(clippy::too_many_arguments)]
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Rgb, alpha: f32, radius: f32) {
        let x0 = x.round().max(0.0) as usize;
        let y0 = y.round().max(0.0) as usize;
        let x1 = ((x + w).round().max(0.0) as usize).min(self.width);
        let y1 = ((y + h).round().max(0.0) as usize).min(self.height);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u32;

        if radius <= 0.0 {
            if a == 255 {
                let value = pack(color);
                for row in y0..y1 {
                    self.pixels[row * self.width + x0..row * self.width + x1].fill(value);
                }
            } else {
                for row in y0..y1 {
                    for px in &mut self.pixels[row * self.width + x0..row * self.width + x1] {
                        *px = blend(*px, color, a);
                    }
                }
            }
            return;
        }

        // Rounded corners: per-pixel signed distance to the rounded box,
        // turned into 1px of anti-aliasing.
        let r = radius.min(w / 2.0).min(h / 2.0);
        let (cx, cy) = (x + w / 2.0, y + h / 2.0);
        let (hx, hy) = (w / 2.0 - r, h / 2.0 - r);
        for row in y0..y1 {
            let py = row as f32 + 0.5;
            for col in x0..x1 {
                let px = col as f32 + 0.5;
                let qx = ((px - cx).abs() - hx).max(0.0);
                let qy = ((py - cy).abs() - hy).max(0.0);
                let distance = (qx * qx + qy * qy).sqrt() - r;
                let coverage = (0.5 - distance).clamp(0.0, 1.0);
                if coverage > 0.0 {
                    let i = row * self.width + col;
                    self.pixels[i] = blend(self.pixels[i], color, (coverage * a as f32) as u32);
                }
            }
        }
    }

    /// Draws a glyph `w` by `h`; `pixel` tells the color and opacity of each
    /// of its pixels.
    fn glyph(
        &mut self,
        x: i32,
        y: i32,
        w: usize,
        h: usize,
        pixel: impl Fn(usize, usize) -> (Rgb, u8),
    ) {
        for gy in 0..h {
            let row = y + gy as i32;
            if row < 0 || row as usize >= self.height {
                continue;
            }
            for gx in 0..w {
                let col = x + gx as i32;
                if col < 0 || col as usize >= self.width {
                    continue;
                }
                let (color, a) = pixel(gx, gy);
                let a = u32::from(a);
                if a == 0 {
                    continue;
                }
                let i = row as usize * self.width + col as usize;
                self.pixels[i] =
                    if a == 255 { pack(color) } else { blend(self.pixels[i], color, a) };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blend_extremes() {
        let red = Rgb::new(255, 0, 0);
        assert_eq!(blend(0x0000ff, red, 255), 0xff0000);
        assert_eq!(blend(0x0000ff, red, 0), 0x0000ff);
        assert_eq!(blend(0x000000, Rgb::new(200, 100, 50), 128), 0x643219);
    }

    #[test]
    fn rect_is_clipped_to_canvas() {
        let mut pixels = vec![0u32; 4 * 3];
        let mut canvas = Canvas { pixels: &mut pixels, width: 4, height: 3 };
        canvas.rect(2.0, 1.0, 10.0, 10.0, Rgb::hex(0xffffff), 1.0, 0.0);
        assert_eq!(pixels, vec![0, 0, 0, 0, 0, 0, 0xffffff, 0xffffff, 0, 0, 0xffffff, 0xffffff]);
    }

    #[test]
    fn rounded_rect_leaves_corners_open() {
        let mut pixels = vec![0u32; 10 * 10];
        let mut canvas = Canvas { pixels: &mut pixels, width: 10, height: 10 };
        canvas.rect(0.0, 0.0, 10.0, 10.0, Rgb::hex(0xffffff), 1.0, 4.0);
        assert_eq!(pixels[0], 0, "corner pixel stays empty");
        assert_eq!(pixels[5 * 10 + 5], 0xffffff, "center is filled");
    }
}
