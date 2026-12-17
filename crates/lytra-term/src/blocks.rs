//! Warp-style command blocks drawn around the terminal text: a separator
//! line between blocks, a red tint behind failed ones and the duration next
//! to each header. The block positions come from the shell integration (see
//! `lytra_term_terminal`); without it the snapshot has no blocks and nothing here
//! draws.

use lytra_term_config::Theme;
use lytra_term_core::{BlockStatus, Rect, ScreenSnapshot};
use lytra_term_render::Painter;

/// Width of the colored edge of a failed block, in logical pixels.
const ERROR_EDGE: f32 = 3.0;

/// Writes "(0.117s)" after the text of each finished block's header.
pub fn annotate(screen: &mut ScreenSnapshot, theme: &Theme) {
    let size = screen.size();
    let blocks = std::mem::take(&mut screen.blocks);
    for block in &blocks {
        let (Some(ms), Ok(row)) = (block.duration_ms, u16::try_from(block.top)) else { continue };
        if row >= size.rows {
            continue;
        }
        let text_end = (0..size.cols)
            .rev()
            .find(|&col| screen.get_mut(col, row).is_some_and(|c| c.ch != ' ' && c.ch != '\0'))
            .map_or(0, |col| col + 1);
        let label = format!(" ({})", format_duration(ms));
        screen.write_str(text_end, row, &label, theme.muted, screen.background);
    }
    screen.blocks = blocks;
}

/// Separators and failed-block tints. Paint before the grid, so the text
/// lands on top. `area` is the terminal area of the window (for clipping),
/// `origin` the top-left of the grid and `row_height` a cell's height.
pub fn paint_backgrounds(
    p: &mut Painter<'_>,
    screen: &ScreenSnapshot,
    theme: &Theme,
    area: Rect,
    origin: [f32; 2],
    row_height: f32,
    scale: f32,
) {
    let row_y = |row: i32| origin[1] + row as f32 * row_height;
    let clip = |top: f32, bottom: f32| {
        let (top, bottom) = (top.max(area.y), bottom.min(area.y + area.h));
        (bottom > top).then(|| Rect::new(area.x, top, area.w, bottom - top))
    };

    for block in &screen.blocks {
        // Blocks are separated by the blank line the prompt prints before
        // each header; the boundary runs through its middle.
        let top = row_y(block.top) - row_height / 2.0;
        let bottom = row_y(block.bottom + 1) + row_height / 2.0;

        if block.status == BlockStatus::Failed
            && let Some(rect) = clip(top, bottom)
        {
            p.rounded_rect(rect, 0.0, theme.error_background, 1.0);
            let edge = (ERROR_EDGE * scale).round();
            p.rounded_rect(Rect { w: edge, ..rect }, 0.0, theme.normal[1], 1.0);
        }
        if block.top > 0
            && let Some(line) = clip(top.round(), top.round() + 1.0)
        {
            p.rounded_rect(line, 0.0, theme.border, 1.0);
        }
    }
}

/// Warp-style durations: "0.117s", "4.210s", "4m 21.00s", "1h 2m 3.00s".
pub fn format_duration(ms: u64) -> String {
    let secs = ms as f64 / 1000.0;
    let (hours, minutes) = (ms / 3_600_000, ms / 60_000 % 60);
    let rest = secs % 60.0;
    match (hours, minutes) {
        (0, 0) => format!("{secs:.3}s"),
        (0, m) => format!("{m}m {rest:.2}s"),
        (h, m) => format!("{h}h {m}m {rest:.2}s"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lytra_term_core::{BlockView, GridSize};

    #[test]
    fn durations_like_warp() {
        assert_eq!(format_duration(117), "0.117s");
        assert_eq!(format_duration(4_210), "4.210s");
        assert_eq!(format_duration(261_000), "4m 21.00s");
        assert_eq!(format_duration(3_723_000), "1h 2m 3.00s");
    }

    #[test]
    fn annotate_writes_after_header_text() {
        let theme = Theme::default();
        let mut s = ScreenSnapshot::default();
        s.reset(GridSize { cols: 20, rows: 2 }, theme.foreground, theme.background);
        s.write_str(0, 0, "~\\x", theme.foreground, theme.background);
        s.blocks.push(BlockView {
            top: 0,
            bottom: 1,
            status: BlockStatus::Succeeded,
            duration_ms: Some(117),
            header_rows: 1,
        });
        annotate(&mut s, &theme);
        let row: String = s.cells()[..20].iter().map(|c| c.ch).collect();
        assert_eq!(row.trim_end(), "~\\x (0.117s)");
        assert_eq!(s.blocks.len(), 1);
    }
}
