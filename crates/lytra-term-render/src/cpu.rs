//! Software backend: rasterizes draw commands into a CPU pixel buffer and
//! hands it to the OS (GDI on Windows) through `softbuffer`.
//!
//! This is the default backend: measured at ~9 MB of memory versus 60-90 MB
//! for the GPU path (most of which is the graphics driver), at a similar CPU
//! cost once frames are capped to the display refresh rate.

use std::num::NonZeroU32;
use std::sync::Arc;

use lytra_term_core::{PixelSize, Rgb};
use softbuffer::AlphaMode;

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
    /// How the system wants the opacity of the pixels.
    alpha: AlphaMode,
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
        // Windows and X11 only offer to ignore it, but it does reach them, and
        // counts in a window created transparent: multiplied, like on Wayland.
        let alpha = [AlphaMode::Premultiplied, AlphaMode::Postmultiplied]
            .into_iter()
            .find(|mode| surface.supports_alpha_mode(*mode))
            .unwrap_or(AlphaMode::Ignored);
        let mut backend = Self { surface, alpha, size: PixelSize::default() };
        backend.resize(size)?;
        Ok(backend)
    }

    pub(crate) fn resize(&mut self, size: PixelSize) -> Result<(), CpuError> {
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return Ok(()); // Minimized.
        };
        self.surface.configure(w, h, self.alpha)?;
        self.size = size;
        Ok(())
    }

    /// `opacity`: that of the background, from 0 to 1.
    pub(crate) fn draw(&mut self, clear: Rgb, opacity: f32, cmds: &[DrawCmd], cache: &GlyphCache) {
        if self.size.width == 0 || self.size.height == 0 {
            return;
        }
        let mut buffer = match self.surface.next_buffer() {
            Ok(buffer) => buffer,
            Err(err) => {
                log::warn!("software buffer unavailable: {err}");
                return;
            }
        };
        let mut canvas = Canvas {
            stride: buffer.byte_stride().get() as usize / size_of::<u32>(),
            pixels: bytemuck::cast_slice_mut(buffer.data_u8()),
            width: self.size.width as usize,
            height: self.size.height as usize,
        };
        let opacity = (opacity.clamp(0.0, 1.0) * 255.0).round() as u32;
        canvas.pixels.fill(pack_at(clear, opacity));

        for cmd in cmds {
            match *cmd {
                DrawCmd::Rect { x, y, w, h, color, alpha, radius, base } => {
                    let color = if base { pack_at(color, opacity) } else { pack(color) };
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

        if self.alpha == AlphaMode::Postmultiplied && opacity < 255 {
            divide_by_opacity(canvas.pixels);
        }

        if let Err(err) = buffer.present() {
            log::warn!("could not present frame: {err}");
        }
    }
}

/// A pixel as softbuffer lays it out: `0xAARRGGBB` in little endian. The
/// color comes multiplied by the opacity, which here is full.
fn pack(c: Rgb) -> u32 {
    u32::from_ne_bytes([c.b, c.g, c.r, 0xff])
}

/// Like [`pack`], with an opacity in `0..=255`.
fn pack_at(c: Rgb, opacity: u32) -> u32 {
    blend(0, pack(c), opacity)
}

/// Goes from the pixel `dst` to `src` as much as `a` says, in `0..=255`. For
/// a solid `src`, that is drawing it over `dst` with coverage `a`.
fn blend(dst: u32, src: u32, a: u32) -> u32 {
    let mix = |shift: u32| {
        let (d, s) = ((dst >> shift) & 0xff, (src >> shift) & 0xff);
        ((d * (255 - a) + s * a + 127) / 255) << shift
    };
    mix(24) | mix(16) | mix(8) | mix(0)
}

/// Undoes the multiplication of the colors by their opacity, for macOS.
fn divide_by_opacity(pixels: &mut [u32]) {
    // Most are the background, one after another.
    let mut last = (0, 0);
    for pixel in pixels {
        if *pixel != last.0 {
            let [b, g, r, a] = pixel.to_ne_bytes();
            let whole = |c: u8| match u32::from(a) {
                0 => 0,
                a => ((u32::from(c) * 255 + a / 2) / a).min(255) as u8,
            };
            last = (*pixel, u32::from_ne_bytes([whole(b), whole(g), whole(r), a]));
        }
        *pixel = last.1;
    }
}

struct Canvas<'a> {
    pixels: &'a mut [u32],
    /// Pixels from one row to the next: some may be left over at the end.
    stride: usize,
    width: usize,
    height: usize,
}

impl Canvas<'_> {
    /// `color` is a pixel, from [`pack`] or [`pack_at`].
    #[allow(clippy::too_many_arguments)]
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: u32, alpha: f32, radius: f32) {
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
                for row in y0..y1 {
                    self.pixels[row * self.stride + x0..row * self.stride + x1].fill(color);
                }
            } else {
                for row in y0..y1 {
                    for px in &mut self.pixels[row * self.stride + x0..row * self.stride + x1] {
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
                    let i = row * self.stride + col;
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
                let (color, a) = (pack(color), u32::from(a));
                if a == 0 {
                    continue;
                }
                let i = row as usize * self.stride + col as usize;
                self.pixels[i] = if a == 255 { color } else { blend(self.pixels[i], color, a) };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blend_extremes() {
        let (red, blue, black) = (0xffff0000, 0xff0000ff, 0xff000000);
        assert_eq!(blend(blue, red, 255), red);
        assert_eq!(blend(blue, red, 0), blue);
        assert_eq!(blend(black, pack(Rgb::new(200, 100, 50)), 128), 0xff643219);
    }

    #[test]
    fn only_the_background_is_see_through() {
        let gray = Rgb::new(100, 100, 100);
        let background = pack_at(gray, 128);
        assert_eq!(background, 0x80323232, "the color is multiplied by the opacity");
        assert_eq!(pack_at(gray, 255), pack(gray));

        let mut pixels = vec![background; 4];
        let mut canvas = Canvas { pixels: &mut pixels, stride: 4, width: 4, height: 1 };
        let white = pack(Rgb::hex(0xffffff));
        canvas.rect(0.0, 0.0, 3.0, 1.0, white, 1.0, 0.0);
        // Painting the background again leaves nothing of what was there.
        canvas.rect(1.0, 0.0, 1.0, 1.0, background, 1.0, 0.0);
        canvas.rect(2.0, 0.0, 2.0, 1.0, background, 0.5, 0.0);
        assert_eq!(pixels[0], white);
        assert_eq!(pixels[1], background);
        assert_eq!(pixels[2], 0xbf989898, "half way to it");
        assert_eq!(pixels[3], background, "no denser for being painted twice");
    }

    #[test]
    fn colors_come_back_whole_for_macos() {
        let color = Rgb::new(200, 100, 0);
        let mut pixels = [pack_at(color, 128), pack(color), pack_at(color, 0)];
        divide_by_opacity(&mut pixels);
        assert_eq!(pixels, [0x80c76400, 0xffc86400, 0]);
    }

    #[test]
    fn rect_is_clipped_to_canvas() {
        // Two pixels are left over at the end of each row.
        let mut pixels = vec![0u32; 6 * 3];
        let mut canvas = Canvas { pixels: &mut pixels, stride: 6, width: 4, height: 3 };
        canvas.rect(2.0, 1.0, 10.0, 10.0, 0xffffff, 1.0, 0.0);
        let (o, x) = (0, 0xffffff);
        assert_eq!(pixels, [[o; 6], [o, o, x, x, o, o], [o, o, x, x, o, o]].concat());
    }

    #[test]
    fn rounded_rect_leaves_corners_open() {
        let mut pixels = vec![0u32; 10 * 10];
        let mut canvas = Canvas { pixels: &mut pixels, stride: 10, width: 10, height: 10 };
        canvas.rect(0.0, 0.0, 10.0, 10.0, 0xffffff, 1.0, 4.0);
        assert_eq!(pixels[0], 0, "corner pixel stays empty");
        assert_eq!(pixels[5 * 10 + 5], 0xffffff, "center is filled");
    }
}
