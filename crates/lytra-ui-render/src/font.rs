//! Font discovery and glyph rasterization.
//!
//! Rasterization uses `ab_glyph` (pure Rust, every platform, lazy parsing). The
//! [`FontSystem`] type is the seam where a platform rasterizer (DirectWrite
//! on Windows, Core Text on macOS) can be plugged in later without touching
//! the backends.

use std::fs::{self, File};
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};

use ab_glyph::{Font as _, FontVec, ScaleFont as _};

use crate::emoji::{EMOJI_VARIANT, EmojiFont, is_emoji};

/// Monospace families tried, in order, when the configured one is missing.
const DEFAULT_MONO_FAMILIES: &[&str] = &[
    BUNDLED_FAMILY,
    "Cascadia Mono",
    "Consolas",
    "Menlo",
    "SF Mono",
    "DejaVu Sans Mono",
    "Liberation Mono",
    "Noto Sans Mono",
    "Courier New",
];

/// Warp's terminal font, shipped inside the app (MIT / Bitstream Vera license,
/// see `fonts/Hack-LICENSE.md`) so it is there on every system. An installed
/// copy is preferred.
const BUNDLED_FAMILY: &str = "Hack";
const HACK_REGULAR: &[u8] = include_bytes!("../fonts/Hack-Regular.ttf");
const HACK_BOLD: &[u8] = include_bytes!("../fonts/Hack-Bold.ttf");

/// Proportional families for interface text (tabs, buttons, labels).
const UI_FAMILIES: &[&str] =
    &["Segoe UI", "SF Pro Text", "Helvetica Neue", "Cantarell", "Noto Sans", "DejaVu Sans"];

/// Italic interface fonts, by file stem.
const UI_ITALIC_STEMS: &[&str] = &["segoeuii", "notosansitalic", "dejavusansoblique"];

/// The bold ones, as bold as those of [`ALIASES`].
const UI_BOLD_ITALIC_STEMS: &[&str] = &["seguisbi", "notosansbolditalic", "dejavusansboldoblique"];

/// Icon fonts, by file stem. Both Windows fonts share the same code points.
const ICON_STEMS: &[&str] = &["segoeicons", "segmdl2"];

/// Font files (by normalized stem) used for characters the main font lacks.
/// They are only parsed the first time they are needed.
const FALLBACK_STEMS: &[&str] =
    &["seguisym", "segoeui", "applesymbols", "dejavusans", "notosanssymbols2regular"];

/// Fonts for Chinese, Japanese and Korean, tried after the others. They take
/// up to 20 MB of memory each, so only a character of those scripts loads
/// them: Japanese, then Korean, then Chinese.
const CJK_STEMS: &[&str] = &[
    "msgothic",
    "malgun",
    "msyh",
    "hiraginosansgb",
    "applesdgothicneo",
    "notosanscjkregular",
    "notosanscjk",
];

/// File stems for families whose files are not named after the family.
const ALIASES: &[(&str, &str, Option<&str>)] = &[
    ("consolas", "consola", Some("consolab")),
    ("couriernew", "cour", Some("courbd")),
    ("lucidaconsole", "lucon", None),
    ("menlo", "menlo", None),
    // Semibold reads better than bold at interface sizes.
    ("segoeui", "segoeui", Some("seguisb")),
];

/// Fonts with emojis in color, by file stem. Those made of pictures instead of
/// shapes (Apple's, some versions of Noto's) are left out by [`EmojiFont`].
const EMOJI_STEMS: &[&str] = &["seguiemj", "notocoloremoji", "notocoloremojiregular"];

/// Which font a piece of text is drawn with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FontKind {
    /// The terminal font.
    Mono,
    MonoBold,
    /// Interface font.
    Ui,
    UiBold,
    /// Interface font, italic (emphasis in Markdown).
    UiItalic,
    UiBoldItalic,
    /// The font for reading, of [`FontOptions::reading`]; without one, the
    /// interface font.
    Reading,
    ReadingBold,
    ReadingItalic,
    ReadingBoldItalic,
    /// Icon font (Segoe Fluent Icons / MDL2 Assets on Windows).
    Icon,
    /// Emojis in color. The painter picks it by itself.
    Emoji,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FontOptions {
    pub family: String,
    /// The family to read text in, if it is not to be the interface's.
    pub reading: Option<String>,
    /// Size in points.
    pub size_pt: f32,
    /// Display scale factor (1.0 = 96 DPI).
    pub scale: f32,
}

impl FontOptions {
    fn pixel_size(&self) -> f32 {
        (self.size_pt * self.scale * 96.0 / 72.0).max(4.0)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum FontError {
    #[error("no usable monospace font found (tried `{0}` and the defaults)")]
    NotFound(String),
}

/// Pixel metrics shared by every terminal cell.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct CellMetrics {
    pub width: f32,
    pub height: f32,
    /// Distance from the cell top to the baseline.
    pub baseline: f32,
    /// Thickness of underline / strikeout / beam cursor.
    pub stroke: f32,
}

/// Cache key of a rasterized glyph. The size is stored in quarter pixels so
/// the key stays hashable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct GlyphKey {
    pub font: FontKind,
    pub ch: char,
    pub size_q: u16,
}

impl GlyphKey {
    pub fn new(font: FontKind, ch: char, px: f32) -> Self {
        Self { font, ch, size_q: (px * 4.0).round().clamp(1.0, f32::from(u16::MAX)) as u16 }
    }

    pub fn px(self) -> f32 {
        f32::from(self.size_q) / 4.0
    }
}

/// What a glyph is made of, 8 bits per value, row by row.
#[derive(Debug, Clone)]
pub(crate) enum Pixels {
    /// How much of each pixel takes the color of the text.
    Coverage(Vec<u8>),
    /// Its own colors: each row has all its reds, then its greens, blues and
    /// alphas, so that it is like four gray pictures side by side.
    Color(Vec<u8>),
}

impl Default for Pixels {
    fn default() -> Self {
        Self::Coverage(Vec::new())
    }
}

/// A rasterized glyph, positioned relative to the pen position on the
/// baseline.
#[derive(Debug, Clone, Default)]
pub(crate) struct RasterGlyph {
    pub width: u32,
    pub height: u32,
    pub left: i32,
    /// Offset from the baseline to the top row (negative = above).
    pub top: i32,
    pub pixels: Pixels,
}

/// Where a glyph comes from.
#[derive(Debug, Clone, Copy)]
enum Slot {
    Mono,
    MonoBold,
    Ui,
    UiBold,
    UiItalic,
    UiBoldItalic,
    Reading,
    ReadingBold,
    ReadingItalic,
    ReadingBoldItalic,
    Icon,
    Fallback(usize),
}

#[derive(Debug)]
enum LazyFont {
    Pending(PathBuf),
    Loaded(Box<Font>),
    Failed,
}

impl LazyFont {
    fn new(path: Option<PathBuf>) -> Self {
        path.map_or(Self::Failed, Self::Pending)
    }

    fn load(&mut self) {
        if let Self::Pending(path) = self {
            *self = load_font(path).map_or(Self::Failed, |font| Self::Loaded(Box::new(font)));
        }
    }

    fn get(&self) -> Option<&Font> {
        match self {
            Self::Loaded(font) => Some(font),
            _ => None,
        }
    }
}

/// The font for reading. Only the regular one is loaded from the start.
#[derive(Debug)]
struct Reading {
    regular: Font,
    bold: LazyFont,
    italic: LazyFont,
    bold_italic: LazyFont,
}

#[derive(Debug)]
pub(crate) struct FontSystem {
    mono: Font,
    mono_bold: Option<Font>,
    ui: Option<Font>,
    ui_bold: Option<Font>,
    ui_italic: Option<Font>,
    ui_bold_italic: LazyFont,
    reading: Option<Reading>,
    icon: Option<Font>,
    emoji: EmojiFont,
    fallbacks: Vec<LazyFont>,
    /// Where the fonts of [`CJK_STEMS`] start in `fallbacks`.
    first_cjk: usize,
    mono_px: f32,
    metrics: CellMetrics,
}

impl FontSystem {
    pub(crate) fn load(options: &FontOptions) -> Result<Self, FontError> {
        let px = options.pixel_size();
        let index = FontIndex::scan();

        let families =
            std::iter::once(options.family.as_str()).chain(DEFAULT_MONO_FAMILIES.iter().copied());
        let (mono, mono_bold) = families
            .filter_map(|family| index.load_family(family).or_else(|| load_bundled(family)))
            .next()
            .ok_or_else(|| FontError::NotFound(options.family.clone()))?;

        let (ui, ui_bold) = UI_FAMILIES
            .iter()
            .find_map(|family| index.load_family(family))
            .map_or((None, None), |(regular, bold)| (Some(regular), bold));

        let ui_italic = UI_ITALIC_STEMS
            .iter()
            .filter_map(|stem| index.find_stem(stem))
            .find_map(|p| load_font(&p));
        let ui_bold_italic =
            LazyFont::new(UI_BOLD_ITALIC_STEMS.iter().find_map(|stem| index.find_stem(stem)));
        let reading = options.reading.as_deref().and_then(|family| index.load_reading(family));

        let icon =
            ICON_STEMS.iter().filter_map(|stem| index.find_stem(stem)).find_map(|p| load_font(&p));

        let find = |stems: &[&str]| -> Vec<LazyFont> {
            stems.iter().filter_map(|stem| index.find_stem(stem)).map(LazyFont::Pending).collect()
        };
        let mut fallbacks = find(FALLBACK_STEMS);
        let first_cjk = fallbacks.len();
        fallbacks.extend(find(CJK_STEMS));

        let metrics = cell_metrics(&mono, px);
        Ok(Self {
            mono,
            mono_bold,
            ui,
            ui_bold,
            ui_italic,
            ui_bold_italic,
            reading,
            icon,
            emoji: EmojiFont::new(EMOJI_STEMS.iter().find_map(|stem| index.find_stem(stem))),
            fallbacks,
            first_cjk,
            mono_px: px,
            metrics,
        })
    }

    pub(crate) fn metrics(&self) -> CellMetrics {
        self.metrics
    }

    pub(crate) fn mono_px(&self) -> f32 {
        self.mono_px
    }

    pub(crate) fn has_icons(&self) -> bool {
        self.icon.is_some()
    }

    pub(crate) fn has_reading(&self) -> bool {
        self.reading.is_some()
    }

    /// The kind whose glyphs are those of `kind`: without a font for reading,
    /// those of the interface, so that they are kept only once.
    pub(crate) fn shared(&self, kind: FontKind) -> FontKind {
        match kind {
            _ if self.reading.is_some() => kind,
            FontKind::Reading => FontKind::Ui,
            FontKind::ReadingBold => FontKind::UiBold,
            FontKind::ReadingItalic => FontKind::UiItalic,
            FontKind::ReadingBoldItalic => FontKind::UiBoldItalic,
            _ => kind,
        }
    }

    /// Ascent and descent (negative) of a font at `px`.
    pub(crate) fn line_metrics(&self, kind: FontKind, px: f32) -> (f32, f32) {
        let (ascent, descent, _) = self.primary(kind).line_metrics(px);
        (ascent, descent)
    }

    pub(crate) fn advance(&mut self, kind: FontKind, ch: char, px: f32) -> f32 {
        // The mark that asks for an emoji takes the second of its two columns,
        // and the one that joins several takes none.
        match ch {
            EMOJI_VARIANT => return self.mono.advance('0', px),
            '\u{200d}' | '\u{fe0e}' => return 0.0,
            _ => {}
        }
        if is_emoji(ch) && self.emoji.has(ch) {
            return self.emoji_width(px);
        }
        self.font_for(kind, ch).advance(ch, px)
    }

    /// Whether `ch` is drawn in color. `variant`: it has [`EMOJI_VARIANT`]
    /// after it.
    pub(crate) fn in_color(&mut self, ch: char, variant: bool) -> bool {
        (variant || is_emoji(ch)) && self.emoji.has(ch)
    }

    /// Two columns, as in the terminal.
    fn emoji_width(&self, px: f32) -> f32 {
        2.0 * self.mono.advance('0', px)
    }

    /// The frame is done: lets go of what only new glyphs need.
    pub(crate) fn end_frame(&mut self) {
        self.emoji.release();
    }

    pub(crate) fn rasterize(&mut self, key: GlyphKey) -> RasterGlyph {
        if key.font == FontKind::Emoji {
            let room = self.emoji_width(key.px());
            return self.emoji.rasterize(key.ch, key.px(), room).unwrap_or_default();
        }
        self.font_for(key.font, key.ch).rasterize(key.ch, key.px())
    }

    /// The preferred font for a kind, ignoring glyph coverage.
    fn primary(&self, kind: FontKind) -> &Font {
        let reading = self.reading.as_ref().map(|reading| &reading.regular);
        match self.shared(kind) {
            FontKind::Mono | FontKind::Icon | FontKind::Emoji => &self.mono,
            FontKind::MonoBold => self.mono_bold.as_ref().unwrap_or(&self.mono),
            FontKind::Ui => self.ui.as_ref().unwrap_or(&self.mono),
            FontKind::UiBold | FontKind::UiBoldItalic => {
                self.ui_bold.as_ref().or(self.ui.as_ref()).unwrap_or(&self.mono)
            }
            // All of a family sit on the same line.
            FontKind::Reading
            | FontKind::ReadingBold
            | FontKind::ReadingItalic
            | FontKind::ReadingBoldItalic => reading.unwrap_or(&self.mono),
            FontKind::UiItalic => {
                self.ui_italic.as_ref().or(self.ui.as_ref()).unwrap_or(&self.mono)
            }
        }
    }

    /// The first font, in preference order, that has a glyph for `ch`.
    fn font_for(&mut self, kind: FontKind, ch: char) -> &Font {
        let kind = self.shared(kind);
        self.wake(kind);
        let order: &[Slot] = match kind {
            FontKind::Mono | FontKind::Emoji => &[Slot::Mono],
            FontKind::MonoBold => &[Slot::MonoBold, Slot::Mono],
            FontKind::Ui => &[Slot::Ui, Slot::Mono],
            FontKind::UiBold => &[Slot::UiBold, Slot::Ui, Slot::Mono],
            FontKind::UiItalic => &[Slot::UiItalic, Slot::Ui, Slot::Mono],
            FontKind::UiBoldItalic => &[Slot::UiBoldItalic, Slot::UiBold, Slot::Ui, Slot::Mono],
            FontKind::Reading => &[Slot::Reading, Slot::Ui, Slot::Mono],
            // A family may lack some: then those of the interface stand out.
            FontKind::ReadingBold => &[Slot::ReadingBold, Slot::UiBold, Slot::Ui, Slot::Mono],
            FontKind::ReadingItalic => &[Slot::ReadingItalic, Slot::UiItalic, Slot::Ui, Slot::Mono],
            FontKind::ReadingBoldItalic => {
                &[Slot::ReadingBoldItalic, Slot::UiBoldItalic, Slot::UiBold, Slot::Ui, Slot::Mono]
            }
            FontKind::Icon => &[Slot::Icon, Slot::Mono],
        };
        let slot = order
            .iter()
            .copied()
            .find(|&slot| self.slot(slot).is_some_and(|font| font.has_glyph(ch)))
            .or_else(|| self.fallback_index(ch).map(Slot::Fallback))
            .unwrap_or(Slot::Mono);
        self.slot(slot).unwrap_or(&self.mono)
    }

    /// Loads the fonts that only text in `kind` needs.
    fn wake(&mut self, kind: FontKind) {
        let own = match (kind, &mut self.reading) {
            (FontKind::ReadingBold, Some(reading)) => &mut reading.bold,
            (FontKind::ReadingItalic, Some(reading)) => &mut reading.italic,
            (FontKind::ReadingBoldItalic, Some(reading)) => &mut reading.bold_italic,
            (FontKind::UiBoldItalic, _) => &mut self.ui_bold_italic,
            _ => return,
        };
        own.load();
        if kind == FontKind::ReadingBoldItalic && own.get().is_none() {
            self.ui_bold_italic.load();
        }
    }

    fn slot(&self, slot: Slot) -> Option<&Font> {
        let reading = self.reading.as_ref();
        match slot {
            Slot::UiBoldItalic => self.ui_bold_italic.get(),
            Slot::Reading => reading.map(|reading| &reading.regular),
            Slot::ReadingBold => reading?.bold.get(),
            Slot::ReadingItalic => reading?.italic.get(),
            Slot::ReadingBoldItalic => reading?.bold_italic.get(),
            Slot::Mono => Some(&self.mono),
            Slot::MonoBold => self.mono_bold.as_ref(),
            Slot::Ui => self.ui.as_ref(),
            Slot::UiBold => self.ui_bold.as_ref(),
            Slot::UiItalic => self.ui_italic.as_ref(),
            Slot::Icon => self.icon.as_ref(),
            Slot::Fallback(index) => self.fallbacks.get(index)?.get(),
        }
    }

    /// Index of the first fallback font that has `ch`, loading fallbacks
    /// lazily as they are tried.
    fn fallback_index(&mut self, ch: char) -> Option<usize> {
        let tried = if is_cjk(ch) { self.fallbacks.len() } else { self.first_cjk };
        self.fallbacks[..tried].iter_mut().position(|slot| {
            slot.load();
            slot.get().is_some_and(|font| font.has_glyph(ch))
        })
    }
}

/// Chinese, Japanese and Korean: letters, their punctuation and the wide and
/// narrow forms.
pub(crate) fn is_cjk(ch: char) -> bool {
    matches!(u32::from(ch),
        0x1100..=0x11ff // Hangul letters
        | 0x2e80..=0xa4cf // radicals, punctuation, kana, bopomofo, Han
        | 0xa960..=0xa97f | 0xac00..=0xd7ff // Hangul
        | 0xf900..=0xfaff | 0xfe30..=0xfe4f | 0xff00..=0xffef
        | 0x20000..=0x3ffff)
}

fn cell_metrics(font: &Font, px: f32) -> CellMetrics {
    let (ascent, descent, gap) = font.line_metrics(px);
    let width = font.advance('M', px).round().max(1.0);
    let height = (ascent - descent + gap).ceil().max(1.0);
    CellMetrics {
        width,
        height,
        baseline: (ascent + gap / 2.0).round(),
        stroke: (px / 14.0).round().max(1.0),
    }
}

/// The font the app ships with, when `family` names it.
fn load_bundled(family: &str) -> Option<(Font, Option<Font>)> {
    if normalize(family) != normalize(BUNDLED_FAMILY) {
        return None;
    }
    let regular = Font::from_bytes(HACK_REGULAR.to_vec()).ok()?;
    log::info!("font `{family}`: bundled");
    Some((regular, Font::from_bytes(HACK_BOLD.to_vec()).ok()))
}

fn load_font(path: &Path) -> Option<Font> {
    let bytes = fs::read(path).map_err(|err| log::warn!("font {}: {err}", path.display())).ok()?;
    Font::from_bytes(bytes).map_err(|err| log::warn!("font {}: {err}", path.display())).ok()
}

/// A font face. Only the file bytes stay in memory: glyph outlines are
/// parsed when a glyph is first rasterized (the glyph cache keeps results).
/// Sizes (`px`) are em sizes in pixels.
struct Font {
    face: FontVec,
    units_per_em: f32,
}

impl std::fmt::Debug for Font {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Font").field("glyphs", &self.face.glyph_count()).finish()
    }
}

impl Font {
    fn from_bytes(bytes: Vec<u8>) -> Result<Self, ab_glyph::InvalidFont> {
        let face = FontVec::try_from_vec(bytes)?;
        let units_per_em = face.units_per_em().unwrap_or(1000.0);
        Ok(Self { face, units_per_em })
    }

    fn has_glyph(&self, ch: char) -> bool {
        self.face.glyph_id(ch).0 != 0
    }

    /// ab_glyph scales by line height; convert from an em size.
    fn scale(&self, px: f32) -> ab_glyph::PxScale {
        ab_glyph::PxScale::from(px * self.face.height_unscaled() / self.units_per_em)
    }

    /// Ascent, descent (negative) and line gap at `px`.
    fn line_metrics(&self, px: f32) -> (f32, f32, f32) {
        let scaled = self.face.as_scaled(self.scale(px));
        (scaled.ascent(), scaled.descent(), scaled.line_gap())
    }

    fn advance(&self, ch: char, px: f32) -> f32 {
        let scaled = self.face.as_scaled(self.scale(px));
        scaled.h_advance(self.face.glyph_id(ch))
    }

    fn rasterize(&self, ch: char, px: f32) -> RasterGlyph {
        let glyph = self
            .face
            .glyph_id(ch)
            .with_scale_and_position(self.scale(px), ab_glyph::point(0.0, 0.0));
        let Some(outline) = self.face.outline_glyph(glyph) else {
            return RasterGlyph::default();
        };
        let bounds = outline.px_bounds();
        let (width, height) = (bounds.width() as u32, bounds.height() as u32);
        let mut coverage = vec![0u8; (width * height) as usize];
        outline.draw(|x, y, c| {
            if let Some(px) = coverage.get_mut((y * width + x) as usize) {
                *px = (c.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        });
        RasterGlyph {
            width,
            height,
            left: bounds.min.x as i32,
            top: bounds.min.y as i32,
            pixels: Pixels::Coverage(coverage),
        }
    }
}

/// Lowercase alphanumerics only: "Cascadia Mono" and "CascadiaMono.ttf"
/// both become "cascadiamono".
fn normalize(name: &str) -> String {
    name.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect()
}

/// Font files available on this system, by normalized file stem.
struct FontIndex {
    files: Vec<(String, PathBuf)>,
}

impl FontIndex {
    fn scan() -> Self {
        let mut files = Vec::new();
        for dir in font_dirs() {
            collect_fonts(&dir, 3, &mut files);
        }
        Self { files }
    }

    fn find_stem(&self, stem: &str) -> Option<PathBuf> {
        self.files.iter().find(|(s, _)| s == stem).map(|(_, path)| path.clone())
    }

    /// Regular and (optional) bold file for a family.
    fn find_family(&self, family: &str) -> Option<(PathBuf, Option<PathBuf>)> {
        let family = normalize(family);
        if let Some((_, regular, bold)) = ALIASES.iter().find(|(name, ..)| *name == family)
            && let Some(regular) = self.find_stem(regular)
        {
            return Some((regular, bold.and_then(|b| self.find_stem(b))));
        }
        let regular =
            self.find_stem(&family).or_else(|| self.find_stem(&format!("{family}regular")))?;
        let bold = self.find_stem(&format!("{family}bold"));
        Some((regular, bold))
    }

    fn load_family(&self, family: &str) -> Option<(Font, Option<Font>)> {
        let (regular_path, bold_path) = self.find_family(family)?;
        let regular = load_font(&regular_path)?;
        log::info!("font `{family}`: {}", regular_path.display());
        let bold = bold_path.and_then(|path| load_font(&path));
        Some((regular, bold))
    }

    /// Any family installed, by the name its files have inside: that of the
    /// files says little ("timesbi", "pala").
    fn load_reading(&self, family: &str) -> Option<Reading> {
        let family = family.trim().to_lowercase();
        // It says enough to look first at those that start the same.
        let start: String = normalize(&family).chars().take(4).collect();
        let (near, rest): (Vec<_>, Vec<_>) =
            self.files.iter().partition(|(stem, _)| stem.starts_with(&start));
        let mut faces = [const { None }; 4];
        for files in [near, rest] {
            for (_, path) in files {
                if let Some(face) = face_names(path, false).and_then(|names| names.face(&family)) {
                    faces[face as usize].get_or_insert_with(|| path.clone());
                }
            }
            if faces[Face::Regular as usize].is_some() {
                break;
            }
        }
        let [regular, bold, italic, bold_italic] = faces;
        let Some(regular) = regular.and_then(|path| load_font(&path)) else {
            log::warn!("font `{family}` for reading: not found");
            return None;
        };
        Some(Reading {
            regular,
            bold: LazyFont::new(bold),
            italic: LazyFont::new(italic),
            bold_italic: LazyFont::new(bold_italic),
        })
    }
}

/// The four of a family that go together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Face {
    Regular,
    Bold,
    Italic,
    BoldItalic,
}

/// What a font says it is called, in English.
#[derive(Debug, Default)]
struct FaceNames {
    /// In groups of up to four: others have the weight in the family.
    family: Option<String>,
    style: Option<String>,
    /// All the weights together, when they do not fit in four.
    whole_family: Option<String>,
    whole_style: Option<String>,
}

impl FaceNames {
    /// Which one of `family` it is, in lower case, if it is.
    fn face(&self, family: &str) -> Option<Face> {
        let is = |name: &Option<String>| {
            name.as_ref().is_some_and(|name| name.trim().to_lowercase() == family)
        };
        let style = if is(&self.family) {
            &self.style
        } else if is(&self.whole_family) {
            &self.whole_style
        } else {
            return None;
        };
        match style.as_deref().map_or("regular".into(), str::to_lowercase).trim() {
            "regular" | "normal" | "roman" | "book" => Some(Face::Regular),
            "bold" => Some(Face::Bold),
            "italic" | "oblique" => Some(Face::Italic),
            "bold italic" | "bold oblique" => Some(Face::BoldItalic),
            _ => None,
        }
    }
}

/// The monospace families installed, plus the one that ships with the app, in
/// alphabetical order: only those [`FontOptions::family`] can load.
pub fn mono_families() -> Vec<String> {
    let index = FontIndex::scan();
    let mut names: Vec<String> = index
        .files
        .iter()
        .filter(|(stem, _)| !["bold", "italic", "oblique"].iter().any(|s| stem.contains(s)))
        .filter_map(|(_, path)| mono_family(path))
        .filter(|name| index.find_family(name).is_some())
        .chain(std::iter::once(BUNDLED_FAMILY.to_owned()))
        .collect();
    names.sort_by_key(|name| name.to_lowercase());
    names.dedup();
    names
}

/// The family of the font in `path` if it says it is monospace.
fn mono_family(path: &Path) -> Option<String> {
    // In English, as the files are named. The typographic family, where there
    // is one, leaves out the weight.
    let names = face_names(path, true)?;
    names.whole_family.or(names.family)
}

/// What the font in `path` is called, with `mono` only if it says it is
/// monospace. Reads only the few bytes that tell: some fonts are 20 MB.
fn face_names(path: &Path, mono: bool) -> Option<FaceNames> {
    let mut file = File::open(path).ok()?;
    let mut read = |at: u32, len: usize| -> Option<Vec<u8>> {
        let mut bytes = vec![0; len];
        file.seek(SeekFrom::Start(at.into())).ok()?;
        file.read_exact(&mut bytes).ok()?;
        Some(bytes)
    };
    let u32_at = |bytes: &[u8], at: usize| -> Option<u32> {
        Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
    };
    let mut start = 0;
    let mut head = read(0, 16)?;
    if head.starts_with(b"ttcf") {
        // Several fonts in a file: the first, which is the one loaded.
        start = u32_at(&head, 12)?;
        head = read(start, 16)?;
    }
    let tables = usize::from(u16::from_be_bytes([head[4], head[5]]));
    let directory = read(start.checked_add(12)?, tables * 16)?;
    let table = |tag: &[u8]| {
        let entry = directory.as_chunks::<16>().0.iter().find(|entry| entry.starts_with(tag))?;
        Some((u32_at(entry, 8)?, u32_at(entry, 12)?))
    };
    let (post, _) = table(b"post")?;
    if mono && u32_at(&read(post.checked_add(12)?, 4)?, 0)? == 0 {
        return None;
    }
    let (names, len) = table(b"name").filter(|&(_, len)| len < 1 << 20)?;
    let names = read(names, len as usize)?;
    let names = ttf_parser::name::Table::parse(&names)?.names;
    let name = |id: u16| {
        names
            .into_iter()
            .filter(|name| name.name_id == id && name.is_unicode())
            .filter(|name| matches!(name.language_id, 0 | 0x409))
            .find_map(|name| name.to_string())
    };
    Some(FaceNames {
        family: name(ttf_parser::name_id::FAMILY),
        style: name(ttf_parser::name_id::SUBFAMILY),
        whole_family: name(ttf_parser::name_id::TYPOGRAPHIC_FAMILY),
        whole_style: name(ttf_parser::name_id::TYPOGRAPHIC_SUBFAMILY),
    })
}

fn collect_fonts(dir: &Path, depth: u8, out: &mut Vec<(String, PathBuf)>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if depth > 0 {
                collect_fonts(&path, depth - 1, out);
            }
            continue;
        }
        let is_font = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "ttf" | "otf" | "ttc"));
        if let (true, Some(stem)) = (is_font, path.file_stem().and_then(|s| s.to_str())) {
            out.push((normalize(stem), path.clone()));
        }
    }
}

fn font_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if cfg!(windows) {
        let windir =
            std::env::var_os("WINDIR").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
        dirs.push(windir.join("Fonts"));
        if let Some(local) = dirs::data_local_dir() {
            dirs.push(local.join("Microsoft").join("Windows").join("Fonts"));
        }
    } else if cfg!(target_os = "macos") {
        dirs.push(PathBuf::from("/System/Library/Fonts"));
        dirs.push(PathBuf::from("/Library/Fonts"));
        if let Some(home) = dirs::home_dir() {
            dirs.push(home.join("Library").join("Fonts"));
        }
    } else {
        dirs.push(PathBuf::from("/usr/share/fonts"));
        dirs.push(PathBuf::from("/usr/local/share/fonts"));
        if let Some(data) = dirs::data_dir() {
            dirs.push(data.join("fonts"));
        }
        if let Some(home) = dirs::home_dir() {
            dirs.push(home.join(".fonts"));
        }
    }
    dirs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hack_ships_with_the_app() {
        let (regular, bold) = load_bundled("Hack").expect("bundled font parses");
        assert!(regular.has_glyph('ñ') && regular.has_glyph('─'));
        assert!(bold.is_some());
        assert!(load_bundled("Cascadia Mono").is_none());
    }

    #[test]
    fn only_chinese_japanese_and_korean_try_their_fonts() {
        assert!("にカ漢汉한ㄱ。Ａ".chars().all(is_cjk));
        assert!(!"añ→✓─●★😀".chars().any(is_cjk));
    }

    #[test]
    fn families_to_pick_from() {
        let hack = concat!(env!("CARGO_MANIFEST_DIR"), "/fonts/Hack-Regular.ttf");
        assert_eq!(mono_family(Path::new(hack)).as_deref(), Some("Hack"));
        assert_eq!(mono_family(Path::new(file!())), None, "not a font");
        let families = mono_families();
        assert_eq!(families.iter().filter(|name| *name == "Hack").count(), 1);
        if cfg!(windows) {
            assert!(families.iter().any(|name| name == "Consolas"), "{families:?}");
            assert!(!families.iter().any(|name| name == "Arial"), "{families:?}");
        }
        println!("{families:?}");
    }

    #[test]
    fn faces_by_the_names_inside() {
        let names = |family: &str, style: &str, whole: Option<(&str, &str)>| FaceNames {
            family: Some(family.into()),
            style: Some(style.into()),
            whole_family: whole.map(|(family, _)| family.into()),
            whole_style: whole.map(|(_, style)| style.into()),
        };
        let georgia = |style: &str| names("Georgia", style, None).face("georgia");
        assert_eq!(georgia("Regular"), Some(Face::Regular));
        assert_eq!(georgia("Bold Italic"), Some(Face::BoldItalic));
        assert_eq!(names("Georgia Pro", "Regular", None).face("georgia"), None);
        let light = names("Segoe UI Light", "Regular", Some(("Segoe UI", "Light")));
        assert_eq!(light.face("segoe ui"), None, "it is not the regular one");
        assert_eq!(light.face("segoe ui light"), Some(Face::Regular));
        let bold = names("Inter", "Bold", Some(("Inter", "Bold")));
        assert_eq!(bold.face("inter"), Some(Face::Bold));
        let hack = concat!(env!("CARGO_MANIFEST_DIR"), "/fonts/Hack-Bold.ttf");
        let hack = face_names(Path::new(hack), false).expect("names");
        assert_eq!(hack.face("hack"), Some(Face::Bold));
    }

    #[test]
    fn without_a_font_for_reading_it_is_the_interface() {
        let options = |reading: Option<&str>| FontOptions {
            family: "Hack".into(),
            reading: reading.map(Into::into),
            size_pt: 10.0,
            scale: 1.0,
        };
        let pairs = [
            (FontKind::Reading, FontKind::Ui),
            (FontKind::ReadingBold, FontKind::UiBold),
            (FontKind::ReadingItalic, FontKind::UiItalic),
            (FontKind::ReadingBoldItalic, FontKind::UiBoldItalic),
        ];
        for reading in [None, Some("No Such Family")] {
            let mut fonts = FontSystem::load(&options(reading)).expect("fonts");
            assert!(!fonts.has_reading());
            for (reading, ui) in pairs {
                assert_eq!(fonts.shared(reading), ui);
                assert_eq!(fonts.line_metrics(reading, 14.0), fonts.line_metrics(ui, 14.0));
                assert_eq!(fonts.advance(reading, 'ñ', 14.0), fonts.advance(ui, 'ñ', 14.0));
            }
        }
        if cfg!(windows) {
            for family in ["Georgia", "times new roman", "Palatino Linotype", "Segoe UI"] {
                let mut fonts = FontSystem::load(&options(Some(family))).expect("fonts");
                assert!(fonts.has_reading(), "{family}");
                let widths = pairs.map(|(kind, _)| fonts.advance(kind, 'm', 100.0));
                let own = fonts.reading.as_ref().expect("reading");
                for face in [&own.bold, &own.italic, &own.bold_italic] {
                    assert!(face.get().is_some(), "{family}: {widths:?}");
                }
            }
        }
    }

    #[test]
    fn normalize_matches_family_and_file_names() {
        assert_eq!(normalize("Cascadia Mono"), "cascadiamono");
        assert_eq!(normalize("DejaVuSansMono-Bold"), "dejavusansmonobold");
    }

    #[test]
    fn family_lookup_uses_aliases_and_suffixes() {
        let index = FontIndex {
            files: vec![
                ("consola".into(), PathBuf::from("consola.ttf")),
                ("consolab".into(), PathBuf::from("consolab.ttf")),
                ("dejavusansmono".into(), PathBuf::from("DejaVuSansMono.ttf")),
                ("dejavusansmonobold".into(), PathBuf::from("DejaVuSansMono-Bold.ttf")),
            ],
        };
        let (regular, bold) = index.find_family("Consolas").expect("alias");
        assert_eq!(regular, PathBuf::from("consola.ttf"));
        assert_eq!(bold, Some(PathBuf::from("consolab.ttf")));

        let (_, bold) = index.find_family("DejaVu Sans Mono").expect("by name");
        assert_eq!(bold, Some(PathBuf::from("DejaVuSansMono-Bold.ttf")));

        assert!(index.find_family("Nope").is_none());
    }

    #[test]
    fn glyph_key_round_trips_quarter_pixels() {
        let key = GlyphKey::new(FontKind::Ui, 'a', 13.3);
        assert_eq!(key.px(), 13.25);
    }
}
