//! Emojis in color.
//!
//! A color font describes an emoji as shapes painted one over another with
//! plain colors and gradients (the `COLR` table). `ttf-parser` reads that
//! description and [`Canvas`] paints it.
//!
//! The font takes more memory than the rest of the app (13 MB on Windows), so
//! it is read when a frame has an emoji not seen before and let go when the
//! frame ends: what was painted stays in the glyph cache.

use std::collections::HashMap;
use std::path::PathBuf;

use ab_glyph_rasterizer::{Point, Rasterizer, point};
use ttf_parser::colr::{
    ClipBox, ColorStop, CompositeMode, GradientExtend, LinearGradient, Paint, Painter,
    RadialGradient, SweepGradient,
};
use ttf_parser::{Face, GlyphId, OutlineBuilder, RgbaColor, Transform};
use unicode_width::UnicodeWidthChar;

use crate::font::{Pixels, RasterGlyph, is_cjk};

/// Follows a character that is text by default to ask for its emoji: ☺ and ☺️.
pub(crate) const EMOJI_VARIANT: char = '\u{fe0f}';

/// Whether `ch` is an emoji without [`EMOJI_VARIANT`] after it. Those are the
/// characters that take two columns and are not Chinese, Japanese or Korean.
pub(crate) fn is_emoji(ch: char) -> bool {
    ch >= '\u{231a}' && ch.width() == Some(2) && !is_cjk(ch)
}

pub(crate) struct EmojiFont {
    path: Option<PathBuf>,
    /// The file, only while a frame needs it.
    bytes: Option<Vec<u8>>,
    /// Whether the font has these characters in color.
    known: HashMap<char, bool>,
}

impl std::fmt::Debug for EmojiFont {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EmojiFont").field("path", &self.path).finish_non_exhaustive()
    }
}

impl EmojiFont {
    pub(crate) fn new(path: Option<PathBuf>) -> Self {
        Self { path, bytes: None, known: HashMap::new() }
    }

    /// Forgets the file until another emoji needs it.
    pub(crate) fn release(&mut self) {
        self.bytes = None;
    }

    fn face(&mut self) -> Option<Face<'_>> {
        if self.bytes.is_none() {
            let path = self.path.as_ref()?;
            match std::fs::read(path) {
                Ok(bytes) => self.bytes = Some(bytes),
                Err(err) => {
                    log::warn!("font {}: {err}", path.display());
                    self.path = None;
                }
            }
        }
        Face::parse(self.bytes.as_ref()?, 0).ok()
    }

    /// Whether the font can paint `ch` in color.
    pub(crate) fn has(&mut self, ch: char) -> bool {
        if let Some(&known) = self.known.get(&ch) {
            return known;
        }
        let has = self
            .face()
            .is_some_and(|face| face.glyph_index(ch).is_some_and(|id| face.is_color_glyph(id)));
        self.known.insert(ch, has);
        has
    }

    /// Paints `ch` at `px` per em, centered in `room` pixels and no wider.
    pub(crate) fn rasterize(&mut self, ch: char, px: f32, room: f32) -> Option<RasterGlyph> {
        let face = self.face()?;
        let id = face.glyph_index(ch)?;
        let mut glyph = paint(&face, id, px)?;
        if glyph.width as f32 > room.ceil() {
            glyph = paint(&face, id, px * room / glyph.width as f32)?;
        }
        glyph.left = ((room - glyph.width as f32) / 2.0).round() as i32;
        Some(glyph)
    }
}

/// The emoji `id` at `px` per em, cut to its visible pixels.
fn paint(face: &Face<'_>, id: GlyphId, px: f32) -> Option<RasterGlyph> {
    let scale = px / f32::from(face.units_per_em());
    let advance = f32::from(face.glyph_hor_advance(id)?) * scale;
    // Around the line of text, with room for what sticks out of it.
    let side = (px * 0.25).ceil();
    let above = (px * 1.4).ceil();
    let below = (px * 0.6).ceil();
    let width = (advance + 2.0 * side).ceil() as usize;
    let height = (above + below) as usize;
    // From the font's units, that go up, to pixels, that go down.
    let to_pixels = Transform::new(scale, 0.0, 0.0, -scale, side, above);
    let mut canvas = Canvas::new(face, width, height, to_pixels);
    face.paint_color_glyph(id, 0, RgbaColor::new(0, 0, 0, 255), &mut canvas)?;
    Some(trim(&canvas.finish(), width, -above as i32))
}

/// Cuts away the empty borders. `top` is where the first row goes.
fn trim(pixels: &[Color], width: usize, top: i32) -> RasterGlyph {
    let visible = |c: &Color| c[3] >= 1.0 / 255.0;
    let rows = || pixels.chunks(width);
    let used = |x: usize| rows().any(|row| visible(&row[x]));
    let (x0, x1) = ((0..width).find(|&x| used(x)), (0..width).rfind(|&x| used(x)));
    let y0 = rows().position(|row| row.iter().any(visible));
    let y1 = pixels.iter().rposition(visible).map(|last| last / width);
    let (Some(x0), Some(x1), Some(y0), Some(y1)) = (x0, x1, y0, y1) else {
        return RasterGlyph::default();
    };
    let (w, h) = (x1 - x0 + 1, y1 - y0 + 1);
    let mut planes = vec![0u8; w * h * 4];
    for (y, row) in rows().skip(y0).take(h).enumerate() {
        for (x, color) in row[x0..=x1].iter().enumerate() {
            let alpha = color[3].clamp(0.0, 1.0);
            for (plane, &value) in color.iter().enumerate() {
                let value = match plane {
                    3 => alpha,
                    _ if alpha > 0.0 => value / alpha,
                    _ => 0.0,
                };
                planes[(y * 4 + plane) * w + x] = (value.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        }
    }
    RasterGlyph {
        width: w as u32,
        height: h as u32,
        left: 0,
        top: top + y0 as i32,
        pixels: Pixels::Color(planes),
    }
}

/// Red, green, blue and alpha from 0 to 1, the first three already
/// multiplied by alpha.
type Color = [f32; 4];

fn premultiplied(color: RgbaColor) -> Color {
    let [r, g, b, a] =
        [color.red, color.green, color.blue, color.alpha].map(|v| f32::from(v) / 255.0);
    [r * a, g * a, b * a, a]
}

/// Paints the shapes of a color glyph.
struct Canvas<'f, 'a> {
    face: &'f Face<'a>,
    width: usize,
    height: usize,
    transform: Transform,
    transforms: Vec<Transform>,
    /// Coverage of the last shape outlined.
    shape: Vec<f32>,
    /// Where painting is allowed: each one already within the one before.
    clips: Vec<Vec<f32>>,
    /// The first one is the result; the rest, groups to put together.
    layers: Vec<(CompositeMode, Vec<Color>)>,
}

impl<'f, 'a> Canvas<'f, 'a> {
    fn new(face: &'f Face<'a>, width: usize, height: usize, transform: Transform) -> Self {
        let size = width * height;
        Self {
            face,
            width,
            height,
            transform,
            transforms: Vec::new(),
            shape: vec![0.0; size],
            clips: Vec::new(),
            layers: vec![(CompositeMode::SourceOver, vec![[0.0; 4]; size])],
        }
    }

    fn finish(mut self) -> Vec<Color> {
        while self.layers.len() > 1 {
            self.pop_layer();
        }
        self.layers.pop().map(|(_, pixels)| pixels).unwrap_or_default()
    }

    fn outline(&self) -> Outline {
        Outline {
            raster: Rasterizer::new(self.width, self.height),
            size: point(self.width as f32, self.height as f32),
            transform: self.transform,
            start: point(0.0, 0.0),
            at: point(0.0, 0.0),
        }
    }

    fn clip_to(&mut self, mut shape: Vec<f32>) {
        if let Some(outer) = self.clips.last() {
            shape.iter_mut().zip(outer).for_each(|(inner, outer)| *inner *= outer);
        }
        self.clips.push(shape);
    }

    /// Paints with the color each point has, in the font's units.
    fn fill(&mut self, color_at: impl Fn(f32, f32) -> Color) {
        let Some(back) = inverse(self.transform) else { return };
        let Some((_, pixels)) = self.layers.last_mut() else { return };
        // A font of the first version outlines and paints, with no clips.
        let mask = self.clips.last().unwrap_or(&self.shape);
        for (i, (pixel, &coverage)) in pixels.iter_mut().zip(mask).enumerate() {
            if coverage <= 0.0 {
                continue;
            }
            let (x, y) = ((i % self.width) as f32 + 0.5, (i / self.width) as f32 + 0.5);
            let at = apply(back, x, y);
            let source = color_at(at.x, at.y).map(|v| v * coverage);
            *pixel = composite(CompositeMode::SourceOver, source, *pixel);
        }
    }
}

impl<'a> Painter<'a> for Canvas<'_, 'a> {
    fn outline_glyph(&mut self, id: GlyphId) {
        let mut outline = self.outline();
        self.face.outline_glyph(id, &mut outline);
        self.shape = outline.coverage();
    }

    fn paint(&mut self, paint: Paint<'a>) {
        match paint {
            Paint::Solid(color) => {
                let color = premultiplied(color);
                self.fill(|_, _| color);
            }
            Paint::LinearGradient(g) => {
                let line = ColorLine::new(g.stops(0, &[]), g.extend);
                self.fill(|x, y| line.at(linear(&g, x, y)));
            }
            Paint::RadialGradient(g) => {
                let line = ColorLine::new(g.stops(0, &[]), g.extend);
                self.fill(|x, y| line.at(radial(&g, x, y)));
            }
            Paint::SweepGradient(g) => {
                let line = ColorLine::new(g.stops(0, &[]), g.extend);
                self.fill(|x, y| line.at(sweep(&g, x, y)));
            }
        }
    }

    fn push_clip(&mut self) {
        let shape = std::mem::take(&mut self.shape);
        self.clip_to(shape);
    }

    fn push_clip_box(&mut self, clip: ClipBox) {
        let mut outline = self.outline();
        outline.move_to(clip.x_min, clip.y_min);
        outline.line_to(clip.x_max, clip.y_min);
        outline.line_to(clip.x_max, clip.y_max);
        outline.line_to(clip.x_min, clip.y_max);
        outline.close();
        self.clip_to(outline.coverage());
    }

    fn pop_clip(&mut self) {
        self.clips.pop();
    }

    fn push_layer(&mut self, mode: CompositeMode) {
        self.layers.push((mode, vec![[0.0; 4]; self.width * self.height]));
    }

    fn pop_layer(&mut self) {
        let Some((mode, source)) = self.layers.pop() else { return };
        let Some((_, backdrop)) = self.layers.last_mut() else { return };
        for (below, above) in backdrop.iter_mut().zip(source) {
            *below = composite(mode, above, *below);
        }
    }

    fn push_transform(&mut self, transform: Transform) {
        self.transforms.push(self.transform);
        self.transform = Transform::combine(self.transform, transform);
    }

    fn pop_transform(&mut self) {
        if let Some(transform) = self.transforms.pop() {
            self.transform = transform;
        }
    }
}

fn apply(t: Transform, x: f32, y: f32) -> Point {
    point(t.a * x + t.c * y + t.e, t.b * x + t.d * y + t.f)
}

fn inverse(t: Transform) -> Option<Transform> {
    let det = t.a * t.d - t.b * t.c;
    if det == 0.0 || !det.is_finite() {
        return None;
    }
    let (a, b, c, d) = (t.d / det, -t.b / det, -t.c / det, t.a / det);
    Some(Transform::new(a, b, c, d, -(a * t.e + c * t.f), -(b * t.e + d * t.f)))
}

/// Turns the outline of a shape into how much of each pixel it covers.
struct Outline {
    raster: Rasterizer,
    size: Point,
    transform: Transform,
    /// In the font's units, like all points before [`Outline::line`].
    start: Point,
    at: Point,
}

impl Outline {
    /// Lines a curve is drawn with: emojis are a few pixels big.
    const STEPS: u8 = 8;

    fn line(&mut self, to: Point) {
        // The rasterizer wants points inside the canvas.
        let pixel = |p: Point| {
            let p = apply(self.transform, p.x, p.y);
            point(p.x.clamp(0.0, self.size.x), p.y.clamp(0.0, self.size.y))
        };
        let (from, end) = (pixel(self.at), pixel(to));
        self.raster.draw_line(from, end);
        self.at = to;
    }

    fn curve(&mut self, at: impl Fn(f32) -> Point) {
        for step in 1..=Self::STEPS {
            self.line(at(f32::from(step) / f32::from(Self::STEPS)));
        }
    }

    fn coverage(&self) -> Vec<f32> {
        let mut coverage = vec![0.0; (self.size.x * self.size.y) as usize];
        self.raster.for_each_pixel(|i, value| coverage[i] = value.min(1.0));
        coverage
    }
}

impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.start = point(x, y);
        self.at = self.start;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.line(point(x, y));
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let from = self.at;
        self.curve(|t| {
            let u = 1.0 - t;
            let mix = |a: f32, b: f32, c: f32| u * u * a + 2.0 * u * t * b + t * t * c;
            point(mix(from.x, x1, x), mix(from.y, y1, y))
        });
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let from = self.at;
        self.curve(|t| {
            let u = 1.0 - t;
            let mix = |a: f32, b: f32, c: f32, d: f32| {
                u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d
            };
            point(mix(from.x, x1, x2, x), mix(from.y, y1, y2, y))
        });
    }

    fn close(&mut self) {
        self.line(self.start);
    }
}

/// The colors of a gradient, by how far along it a point is.
struct ColorLine {
    /// In order.
    stops: Vec<(f32, Color)>,
    extend: GradientExtend,
}

impl ColorLine {
    fn new(stops: impl Iterator<Item = ColorStop>, extend: GradientExtend) -> Self {
        let mut stops: Vec<_> =
            stops.map(|stop| (stop.stop_offset, premultiplied(stop.color))).collect();
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        Self { stops, extend }
    }

    /// Nothing is painted where the gradient does not reach (`None`).
    fn at(&self, t: Option<f32>) -> Color {
        let (Some(t), Some(first), Some(last)) = (t, self.stops.first(), self.stops.last()) else {
            return [0.0; 4];
        };
        let length = last.0 - first.0;
        let t = match self.extend {
            GradientExtend::Repeat if length > 0.0 => first.0 + (t - first.0).rem_euclid(length),
            GradientExtend::Reflect if length > 0.0 => {
                let along = (t - first.0).rem_euclid(2.0 * length);
                first.0 + along.min(2.0 * length - along)
            }
            _ => t,
        };
        let next = self.stops.partition_point(|stop| stop.0 <= t);
        if next == 0 {
            return first.1;
        }
        let Some(&(end, after)) = self.stops.get(next) else { return last.1 };
        let (start, before) = self.stops[next - 1];
        let mix = (t - start) / (end - start);
        std::array::from_fn(|i| before[i] + (after[i] - before[i]) * mix)
    }
}

/// How far `(x, y)` is along the gradient, from 0 to 1 between its points.
fn linear(g: &LinearGradient<'_>, x: f32, y: f32) -> Option<f32> {
    // The third point tilts the lines of equal color: only the part of the
    // way to the second one that crosses them counts.
    let (dx, dy) = (g.x1 - g.x0, g.y1 - g.y0);
    let (tilt_x, tilt_y) = (g.x2 - g.x0, g.y2 - g.y0);
    let (across_x, across_y) = (tilt_y, -tilt_x);
    let length = dx * across_x + dy * across_y;
    (length != 0.0).then(|| ((x - g.x0) * across_x + (y - g.y0) * across_y) / length)
}

/// The circle that passes through `(x, y)` among those between the two of
/// the gradient; the last one, when there are two.
fn radial(g: &RadialGradient<'_>, x: f32, y: f32) -> Option<f32> {
    let (cx, cy, dr) = (g.x1 - g.x0, g.y1 - g.y0, g.r1 - g.r0);
    let (px, py) = (x - g.x0, y - g.y0);
    let a = cx * cx + cy * cy - dr * dr;
    let b = px * cx + py * cy + g.r0 * dr;
    let c = px * px + py * py - g.r0 * g.r0;
    let exists = |t: &f32| g.r0 + t * dr >= 0.0;
    if a.abs() < 1e-3 {
        return (b != 0.0).then(|| c / (2.0 * b)).filter(exists);
    }
    let root = b * b - a * c;
    if root < 0.0 {
        return None;
    }
    let (one, other) = ((b + root.sqrt()) / a, (b - root.sqrt()) / a);
    [one.max(other), one.min(other)].into_iter().find(exists)
}

/// How far the angle of `(x, y)` is between those of the gradient.
fn sweep(g: &SweepGradient<'_>, x: f32, y: f32) -> Option<f32> {
    // Half turns, stored less one.
    let (start, end) = (g.start_angle + 1.0, g.end_angle + 1.0);
    let angle = (y - g.center_y).atan2(x - g.center_x) / std::f32::consts::PI;
    let angle = angle.rem_euclid(2.0);
    (end != start).then(|| (angle - start) / (end - start))
}

/// Puts `s` over `d` (W3C Compositing and Blending).
fn composite(mode: CompositeMode, s: Color, d: Color) -> Color {
    use CompositeMode as Mode;
    let (sa, da) = (s[3], d[3]);
    // How much of each one stays.
    let parts = |of_s: f32, of_d: f32| std::array::from_fn(|i| s[i] * of_s + d[i] * of_d);
    // Mixes the colors where both are; `mix` gets them multiplied by alpha.
    let blend = |mix: fn(f32, f32, f32, f32) -> f32| {
        std::array::from_fn(|i| match i {
            3 => sa + da - sa * da,
            _ => s[i] * (1.0 - da) + d[i] * (1.0 - sa) + mix(s[i], d[i], sa, da),
        })
    };
    let hard_light = |s: f32, d: f32, sa: f32, da: f32| {
        if 2.0 * s <= sa { 2.0 * s * d } else { sa * da - 2.0 * (da - d) * (sa - s) }
    };
    match mode {
        Mode::Clear => [0.0; 4],
        Mode::Source => s,
        Mode::Destination => d,
        Mode::DestinationOver => parts(1.0 - da, 1.0),
        Mode::SourceIn => parts(da, 0.0),
        Mode::DestinationIn => parts(0.0, sa),
        Mode::SourceOut => parts(1.0 - da, 0.0),
        Mode::DestinationOut => parts(0.0, 1.0 - sa),
        Mode::SourceAtop => parts(da, 1.0 - sa),
        Mode::DestinationAtop => parts(1.0 - da, sa),
        Mode::Xor => parts(1.0 - da, 1.0 - sa),
        Mode::Plus => std::array::from_fn(|i| (s[i] + d[i]).min(1.0)),
        Mode::Screen => blend(|s, d, sa, da| s * da + d * sa - s * d),
        Mode::Multiply => blend(|s, d, _, _| s * d),
        Mode::Darken => blend(|s, d, sa, da| (s * da).min(d * sa)),
        Mode::Lighten => blend(|s, d, sa, da| (s * da).max(d * sa)),
        Mode::HardLight => blend(hard_light),
        Mode::Overlay => {
            blend(
                |s, d, sa, da| {
                    if 2.0 * d <= da { 2.0 * s * d } else { sa * da - 2.0 * (da - d) * (sa - s) }
                },
            )
        }
        Mode::Difference => blend(|s, d, sa, da| (s * da - d * sa).abs()),
        Mode::Exclusion => blend(|s, d, sa, da| s * da + d * sa - 2.0 * s * d),
        // The rest are not in the fonts seen so far: the plain one.
        _ => parts(1.0, 1.0 - sa),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Color = [1.0, 0.0, 0.0, 1.0];
    const BLUE: Color = [0.0, 0.0, 1.0, 1.0];
    const CLEAR: Color = [0.0; 4];

    #[test]
    fn text_symbols_are_not_emojis_by_themselves() {
        assert!("😊🚀✅⭐✨".chars().all(is_emoji));
        assert!(!"a1✳☺❤✓⚠한日。".chars().any(is_emoji));
    }

    fn line(extend: GradientExtend) -> ColorLine {
        ColorLine { stops: vec![(0.0, RED), (1.0, BLUE)], extend }
    }

    #[test]
    fn gradients_mix_their_colors_and_go_on_past_the_ends() {
        let pad = line(GradientExtend::Pad);
        assert_eq!(pad.at(Some(0.5)), [0.5, 0.0, 0.5, 1.0]);
        assert_eq!(pad.at(Some(-1.0)), RED);
        assert_eq!(pad.at(Some(3.0)), BLUE);
        assert_eq!(pad.at(None), CLEAR);
        assert_eq!(line(GradientExtend::Repeat).at(Some(2.25)), [0.75, 0.0, 0.25, 1.0]);
        assert_eq!(line(GradientExtend::Reflect).at(Some(1.25)), [0.25, 0.0, 0.75, 1.0]);
    }

    #[test]
    fn inverse_undoes_a_transform() {
        let t = Transform::new(2.0, 0.5, -1.0, 3.0, 7.0, -4.0);
        let there = apply(t, 3.0, 5.0);
        let back = apply(inverse(t).expect("invertible"), there.x, there.y);
        assert!((back.x - 3.0).abs() < 1e-4 && (back.y - 5.0).abs() < 1e-4);
        assert!(inverse(Transform::new(0.0, 0.0, 0.0, 0.0, 1.0, 1.0)).is_none());
    }

    #[test]
    fn compositing_keeps_what_each_mode_says() {
        use CompositeMode::{DestinationOut, Multiply, SourceIn, SourceOver};
        assert_eq!(composite(SourceOver, RED, BLUE), RED);
        assert_eq!(composite(SourceOver, CLEAR, BLUE), BLUE);
        assert_eq!(composite(SourceIn, RED, CLEAR), CLEAR);
        assert_eq!(composite(DestinationOut, RED, BLUE), CLEAR);
        assert_eq!(composite(Multiply, RED, BLUE), [0.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn a_glyph_is_cut_to_its_visible_pixels() {
        let mut pixels = vec![CLEAR; 5 * 4];
        pixels[5 + 2] = [0.25, 0.0, 0.0, 0.5];
        pixels[2 * 5 + 3] = BLUE;
        let glyph = trim(&pixels, 5, -3);
        assert_eq!((glyph.width, glyph.height, glyph.top), (2, 2, -2));
        let Pixels::Color(planes) = glyph.pixels else { panic!("has colors") };
        // Each row: reds, greens, blues, alphas; no longer multiplied by it.
        assert_eq!(planes[..8], [128, 0, 0, 0, 0, 0, 128, 0]);
        assert_eq!(planes[8..], [0, 0, 0, 0, 0, 255, 0, 255]);
        assert_eq!(trim(&[CLEAR; 4], 2, 0).width, 0);
    }

    #[test]
    fn without_a_font_nothing_is_in_color() {
        let mut font = EmojiFont::new(None);
        assert!(!font.has('😊'));
        assert!(font.rasterize('😊', 13.0, 16.0).is_none());
    }

    #[cfg(windows)]
    #[test]
    fn windows_emojis_have_colors_and_fit_two_columns() {
        let mut font = EmojiFont::new(Some(r"C:\Windows\Fonts\seguiemj.ttf".into()));
        assert!(!font.has('a'));
        if !font.has('😊') {
            return; // A Windows without the font.
        }
        let glyph = font.rasterize('😊', 13.0, 16.0).expect("a glyph");
        assert!((10..=16).contains(&glyph.width), "{} wide", glyph.width);
        let Pixels::Color(planes) = &glyph.pixels else { panic!("has colors") };
        // The middle of the face is yellow.
        let (w, y) = (glyph.width as usize, glyph.height as usize / 2);
        let [r, g, b, a] = [0, 1, 2, 3].map(|plane| planes[(y * 4 + plane) * w + w / 2]);
        assert!(a > 250 && r > 200 && g > 120 && b < 120, "{r} {g} {b} {a}");
        font.release();
        assert!(font.bytes.is_none() && font.has('😊'), "known without the file");
    }
}
