//! CPU-side bookkeeping of the glyph atlas texture.

/// Gap between glyphs, so sampling never bleeds into a neighbor.
const PADDING: u32 = 1;

/// A region of the atlas, in texels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AtlasRegion {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// Simple shelf (row) packer. Glyphs of one font size have similar heights,
/// so shelves waste little space and allocation is O(1).
#[derive(Debug)]
pub(crate) struct ShelfPacker {
    size: u32,
    cursor_x: u32,
    cursor_y: u32,
    shelf_height: u32,
}

impl ShelfPacker {
    pub(crate) fn new(size: u32) -> Self {
        Self { size, cursor_x: 0, cursor_y: 0, shelf_height: 0 }
    }

    pub(crate) fn size(&self) -> u32 {
        self.size
    }

    /// Reserves `width` x `height` texels, or `None` when the atlas is full.
    pub(crate) fn allocate(&mut self, width: u32, height: u32) -> Option<AtlasRegion> {
        let (w, h) = (width + PADDING, height + PADDING);
        if w > self.size || h > self.size {
            return None;
        }
        if self.cursor_x + w > self.size {
            // Start a new shelf.
            self.cursor_y += self.shelf_height;
            self.cursor_x = 0;
            self.shelf_height = 0;
        }
        if self.cursor_y + h > self.size {
            return None;
        }
        let region = AtlasRegion { x: self.cursor_x, y: self.cursor_y, width, height };
        self.cursor_x += w;
        self.shelf_height = self.shelf_height.max(h);
        Some(region)
    }

    pub(crate) fn clear(&mut self) {
        *self = Self::new(self.size);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_left_to_right_then_new_shelf() {
        let mut p = ShelfPacker::new(10);
        assert_eq!(p.allocate(4, 3).map(|r| (r.x, r.y)), Some((0, 0)));
        assert_eq!(p.allocate(4, 2).map(|r| (r.x, r.y)), Some((5, 0)));
        // Does not fit on the first shelf (needs 5 texels, 0 left).
        assert_eq!(p.allocate(4, 2).map(|r| (r.x, r.y)), Some((0, 4)));
    }

    #[test]
    fn reports_full_and_recovers_after_clear() {
        let mut p = ShelfPacker::new(8);
        assert!(p.allocate(7, 7).is_some());
        assert!(p.allocate(7, 7).is_none());
        assert!(p.allocate(20, 1).is_none());
        p.clear();
        assert!(p.allocate(7, 7).is_some());
    }
}
