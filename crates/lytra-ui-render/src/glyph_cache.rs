//! CPU-side cache of rasterized glyphs, shared by both backends.

use std::collections::HashMap;

use crate::font::{FontSystem, GlyphKey, RasterGlyph};

/// Above this many glyphs the cache is emptied between frames, which bounds
/// memory when a program prints many distinct characters.
const MAX_GLYPHS: usize = 4096;

/// Index of a glyph in the cache. Only valid for the cache generation it was
/// issued in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct GlyphId(u32);

#[derive(Debug, Default)]
pub(crate) struct GlyphCache {
    ids: HashMap<GlyphKey, Option<GlyphId>>,
    glyphs: Vec<RasterGlyph>,
    /// Bumped on every clear so backends can drop data derived from old ids.
    generation: u64,
}

impl GlyphCache {
    /// The glyph for `key`, rasterizing it on first use. `None` means it has
    /// no visible pixels (e.g. a space).
    pub(crate) fn get(&mut self, key: GlyphKey, fonts: &mut FontSystem) -> Option<GlyphId> {
        if let Some(id) = self.ids.get(&key) {
            return *id;
        }
        let glyph = fonts.rasterize(key);
        let id = (glyph.width > 0 && glyph.height > 0).then(|| {
            self.glyphs.push(glyph);
            GlyphId((self.glyphs.len() - 1) as u32)
        });
        self.ids.insert(key, id);
        id
    }

    pub(crate) fn glyph(&self, id: GlyphId) -> &RasterGlyph {
        &self.glyphs[id.0 as usize]
    }

    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    pub(crate) fn clear(&mut self) {
        self.ids.clear();
        self.glyphs.clear();
        self.generation += 1;
    }

    /// Called before building a frame.
    pub(crate) fn trim(&mut self) {
        if self.glyphs.len() > MAX_GLYPHS {
            self.clear();
        }
    }
}
