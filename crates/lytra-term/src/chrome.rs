//! Window chrome: our own title bar with the tabs and the window buttons.
//!
//! The native title bar is turned off; this module lays out the strip,
//! answers "what is under the pointer?" and paints it. Layout and hit
//! testing are pure functions of the window width, so they are unit-tested.

use lytra_term_config::Theme;
use lytra_term_core::{Rect, Rgb};
use lytra_term_render::{FontKind, Painter, TextStyle};
use winit::window::ResizeDirection;

/// Sizes in logical pixels (multiplied by the display scale).
const TITLE_HEIGHT: f32 = 40.0;
const TAB_MAX_WIDTH: f32 = 200.0;
const TAB_MIN_WIDTH: f32 = 90.0;
const TAB_CLOSE_WIDTH: f32 = 28.0;
const NEW_TAB_WIDTH: f32 = 36.0;
const WINDOW_BUTTON_WIDTH: f32 = 46.0;
const SETTINGS_WIDTH: f32 = 40.0;
const SIDEBAR_BUTTON_WIDTH: f32 = 44.0;
/// Empty strip kept free so the window can always be dragged.
const MIN_DRAG_WIDTH: f32 = 48.0;
const TITLE_FONT_SIZE: f32 = 12.5;
const ICON_SIZE: f32 = 11.0;
const WINDOW_ICON_SIZE: f32 = 10.0;
/// Width of the invisible resize border around the window.
pub const RESIZE_BORDER: f32 = 6.0;

/// An icon: its code point in Segoe Fluent Icons / MDL2 Assets, and a text
/// character drawn instead where that font is missing (Linux, macOS).
#[derive(Debug, Clone, Copy)]
pub struct Icon {
    pub glyph: char,
    pub fallback: char,
}

const ICON_ADD: Icon = Icon { glyph: '\u{E710}', fallback: '+' };
pub const ICON_CLOSE: Icon = Icon { glyph: '\u{E8BB}', fallback: '×' };
const ICON_MINIMIZE: Icon = Icon { glyph: '\u{E921}', fallback: '–' };
const ICON_MAXIMIZE: Icon = Icon { glyph: '\u{E922}', fallback: '□' };
const ICON_RESTORE: Icon = Icon { glyph: '\u{E923}', fallback: '❐' };
const ICON_SETTINGS: Icon = Icon { glyph: '\u{E713}', fallback: '⚙' };

/// What is under the pointer in the title bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChromeHit {
    Tab(usize),
    CloseTab(usize),
    NewTab,
    /// Shows or hides the file explorer on the left.
    Sidebar,
    /// The gear: opens the settings tab.
    Settings,
    Minimize,
    Maximize,
    Close,
    /// Empty title bar: drag to move, double-click to maximize.
    Caption,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct TabRects {
    body: Rect,
    close: Rect,
}

/// What a tab shows.
#[derive(Debug, Clone, Copy)]
pub struct TabView<'a> {
    pub title: &'a str,
    pub active: bool,
    /// The settings, with a gear for an icon.
    pub settings: bool,
    /// Something ended there, or asks for an answer, and nobody looked yet.
    pub attention: bool,
}

/// Visual state that changes without a relayout.
#[derive(Debug, Clone, Copy, Default)]
pub struct ChromeState {
    pub hover: Option<ChromeHit>,
    pub maximized: bool,
    pub sidebar_open: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Chrome {
    scale: f32,
    height: f32,
    width: f32,
    tabs: Vec<TabRects>,
    sidebar: Rect,
    new_tab: Rect,
    settings: Rect,
    minimize: Rect,
    maximize: Rect,
    close: Rect,
}

impl Chrome {
    pub fn layout(width: f32, scale: f32, tab_count: usize) -> Self {
        let s = |v: f32| (v * scale).round();
        let height = s(TITLE_HEIGHT);
        let button = s(WINDOW_BUTTON_WIDTH);

        let close = Rect { x: width - button, y: 0.0, w: button, h: height };
        let maximize = Rect { x: close.x - button, ..close };
        let minimize = Rect { x: maximize.x - button, ..close };
        let settings = Rect { x: minimize.x - s(SETTINGS_WIDTH), w: s(SETTINGS_WIDTH), ..close };

        // Tabs share what is left between the margin and the window buttons.
        let sidebar = Rect { x: 0.0, y: 0.0, w: s(SIDEBAR_BUTTON_WIDTH), h: height };
        let tabs_start = sidebar.w;
        let available = (settings.x - s(MIN_DRAG_WIDTH) - s(NEW_TAB_WIDTH) - tabs_start).max(0.0);
        let tab_width = if tab_count == 0 {
            0.0
        } else {
            (available / tab_count as f32).clamp(s(TAB_MIN_WIDTH), s(TAB_MAX_WIDTH)).floor()
        };

        let close_w = s(TAB_CLOSE_WIDTH);
        let tabs = (0..tab_count)
            .map(|i| {
                let body =
                    Rect { x: tabs_start + i as f32 * tab_width, y: 0.0, w: tab_width, h: height };
                let close = Rect { x: body.x + body.w - close_w, y: 0.0, w: close_w, h: height };
                TabRects { body, close }
            })
            .collect();

        let new_tab = Rect {
            x: tabs_start + tab_count as f32 * tab_width,
            y: 0.0,
            w: s(NEW_TAB_WIDTH),
            h: height,
        };

        Self { scale, height, width, tabs, sidebar, new_tab, settings, minimize, maximize, close }
    }

    pub fn height(&self) -> f32 {
        self.height
    }

    /// Where the button `hit` is.
    pub fn rect(&self, hit: ChromeHit) -> Option<Rect> {
        match hit {
            ChromeHit::Tab(i) => self.tabs.get(i).map(|tab| tab.body),
            ChromeHit::CloseTab(i) => self.tabs.get(i).map(|tab| tab.close),
            ChromeHit::NewTab => Some(self.new_tab),
            ChromeHit::Sidebar => Some(self.sidebar),
            ChromeHit::Settings => Some(self.settings),
            ChromeHit::Minimize => Some(self.minimize),
            ChromeHit::Maximize => Some(self.maximize),
            ChromeHit::Close => Some(self.close),
            ChromeHit::Caption => None,
        }
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<ChromeHit> {
        if y < 0.0 || y >= self.height || x < 0.0 || x >= self.width {
            return None;
        }
        let buttons = [
            (self.close, ChromeHit::Close),
            (self.maximize, ChromeHit::Maximize),
            (self.minimize, ChromeHit::Minimize),
            (self.new_tab, ChromeHit::NewTab),
            (self.settings, ChromeHit::Settings),
            (self.sidebar, ChromeHit::Sidebar),
        ];
        if let Some((_, hit)) = buttons.iter().find(|(rect, _)| rect.contains(x, y)) {
            return Some(*hit);
        }
        for (i, tab) in self.tabs.iter().enumerate() {
            if tab.close.contains(x, y) {
                return Some(ChromeHit::CloseTab(i));
            }
            if tab.body.contains(x, y) {
                return Some(ChromeHit::Tab(i));
            }
        }
        Some(ChromeHit::Caption)
    }

    pub fn paint(
        &self,
        p: &mut Painter<'_>,
        theme: &Theme,
        tabs: &[TabView<'_>],
        state: ChromeState,
    ) {
        let s = |v: f32| (v * self.scale).round();
        let title_style =
            TextStyle { font: FontKind::Ui, size: s(TITLE_FONT_SIZE), color: theme.muted };
        let text_h = p.line_height(title_style);

        for (i, (tab, rects)) in tabs.iter().zip(&self.tabs).enumerate() {
            let body = rects.body;
            let hovered = state.hover == Some(ChromeHit::Tab(i))
                || state.hover == Some(ChromeHit::CloseTab(i));

            let color = if tab.active || tab.attention { theme.foreground } else { theme.muted };
            let behind = match (tab.active, hovered) {
                (true, true) => theme.surface.mix(theme.foreground, 0.06),
                (true, false) => theme.surface,
                (false, true) => theme.background.mix(theme.surface, 0.6),
                (false, false) => theme.background,
            };
            p.rect(body.x, body.y, body.w, body.h, behind);
            let mark_color = if tab.active { theme.accent } else { theme.muted };
            let icon_box = s(16.0);
            let icon_x = body.x + s(12.0);
            let mark = Rect::new(icon_x, body.y, icon_box, body.h).centered(icon_box, icon_box);
            if tab.settings {
                button_icon(p, mark, ICON_SETTINGS, s(ICON_SIZE + 2.0), mark_color);
            } else {
                lytra_mark(p, mark, mark_color, behind);
            }
            let text_x = icon_x + icon_box + s(8.0);
            let show_close = tab.active || hovered;
            let text_end =
                if show_close || tab.attention { rects.close.x } else { body.x + body.w - s(10.0) };
            let style = TextStyle { color, ..title_style };
            p.text_clipped(text_x, (body.h - text_h) / 2.0, tab.title, style, text_end - text_x);

            if show_close {
                let close = rects.close;
                if state.hover == Some(ChromeHit::CloseTab(i)) {
                    let size = s(20.0);
                    p.rounded_rect(close.centered(size, size), s(4.0), theme.border, 1.0);
                }
                button_icon(p, close, ICON_CLOSE, s(8.0), color);
            } else if tab.attention {
                let dot = s(8.0);
                p.rounded_rect(rects.close.centered(dot, dot), dot / 2.0, theme.accent, 1.0);
            }

            // Thin separator between two inactive tabs.
            let next_active = tabs.get(i + 1).is_some_and(|t| t.active);
            if !tab.active && !next_active {
                let h = s(16.0);
                p.rect(body.x + body.w - 1.0, (body.h - h) / 2.0, 1.0, h, theme.border);
            }
        }

        let hover = |hit: ChromeHit| state.hover == Some(hit);
        let sidebar = self.sidebar;
        if hover(ChromeHit::Sidebar) {
            p.rect(sidebar.x, 0.0, sidebar.w, self.height, theme.surface);
        }
        let sidebar_color = if state.sidebar_open || hover(ChromeHit::Sidebar) {
            theme.foreground
        } else {
            theme.muted
        };
        let behind = if hover(ChromeHit::Sidebar) { theme.surface } else { theme.background };
        crate::icons::sidebar(p, sidebar, s(16.0), sidebar_color, behind);

        if hover(ChromeHit::NewTab) {
            p.rect(self.new_tab.x, 0.0, self.new_tab.w, self.height, theme.surface);
        }
        button_icon(p, self.new_tab, ICON_ADD, s(ICON_SIZE), theme.foreground);

        // The gear: muted until the pointer is on it, so it does not
        // compete with the window buttons.
        let settings = self.settings;
        let gear_color = if hover(ChromeHit::Settings) {
            p.rect(settings.x, 0.0, settings.w, self.height, theme.surface);
            theme.foreground
        } else {
            theme.muted
        };
        button_icon(p, settings, ICON_SETTINGS, s(ICON_SIZE + 1.0), gear_color);

        for (rect, hit, icon) in [
            (self.minimize, ChromeHit::Minimize, ICON_MINIMIZE),
            (
                self.maximize,
                ChromeHit::Maximize,
                if state.maximized { ICON_RESTORE } else { ICON_MAXIMIZE },
            ),
            (self.close, ChromeHit::Close, ICON_CLOSE),
        ] {
            let mut color = theme.foreground;
            if hover(hit) {
                let bg = if hit == ChromeHit::Close { theme.danger } else { theme.surface };
                p.rect(rect.x, rect.y, rect.w, rect.h, bg);
                if hit == ChromeHit::Close {
                    color = Rgb::hex(0xffffff);
                }
            }
            button_icon(p, rect, icon, s(WINDOW_ICON_SIZE), color);
        }

        p.rect(0.0, self.height - 1.0, self.width, 1.0, theme.border);
    }
}

/// Height of the bar on top of each pane, when a tab has several.
pub const PANE_HEADER_HEIGHT: f32 = 30.0;

/// The X of a pane's bar, at its right end.
pub fn pane_close_rect(header: Rect, scale: f32) -> Rect {
    let w = (TAB_CLOSE_WIDTH * scale).round();
    Rect { x: header.x + header.w - w - (4.0 * scale).round(), w, ..header }
}

/// The bar on top of a pane, like Warp's: the terminal badge and title in
/// the middle and an X to close the pane at the right.
pub fn paint_pane_header(
    p: &mut Painter<'_>,
    theme: &Theme,
    header: Rect,
    scale: f32,
    title: &str,
    focused: bool,
    close_hovered: bool,
) {
    let s = |v: f32| (v * scale).round();
    let color = if focused { theme.foreground } else { theme.muted };
    // The focused pane: an accent line along the top of its bar (Warp
    // marks it with a corner triangle instead).
    if focused {
        p.rect(header.x, header.y, header.w, s(2.0).max(2.0), theme.accent);
    }
    let badge_color = if focused { theme.accent } else { theme.muted };

    let close = pane_close_rect(header, scale);
    if close_hovered {
        let size = s(20.0);
        p.rounded_rect(close.centered(size, size), s(4.0), theme.border, 1.0);
    }
    button_icon(p, close, ICON_CLOSE, s(8.0), color);

    // Badge and title, centered, clipped clear of the X.
    let style = TextStyle { font: FontKind::Ui, size: s(TITLE_FONT_SIZE), color };
    let icon_box = s(16.0);
    let gap = s(8.0);
    let room = (header.w - 2.0 * (header.x + header.w - close.x) - icon_box - gap).max(0.0);
    let text_w = p.measure(title, style).min(room);
    let start = header.x + ((header.w - icon_box - gap - text_w) / 2.0).round();
    let badge = Rect::new(start, header.y, icon_box, header.h).centered(icon_box, icon_box);
    lytra_mark(p, badge, badge_color, theme.background);
    let text_y = header.y + ((header.h - p.line_height(style)) / 2.0).round();
    p.text_clipped(start + icon_box + gap, text_y, title, style, room);
}

/// The Lytra Term symbol (three stacked cards, the front one with a ">_"
/// cut out of it) in `rect`, over a background of color `bg`. Drawn on the
/// 16 px grid of the icon's small, pixel-tuned version
/// (`assets/icon/mark-16.svg`): each card hides the corner of the one behind
/// it behind a 1-unit gap of background.
pub fn lytra_mark(p: &mut Painter<'_>, rect: Rect, color: Rgb, bg: Rgb) {
    let u = rect.w.min(rect.h) / 16.0;
    let at = |x: f32, y: f32, w: f32, h: f32| {
        Rect::new(
            rect.x + (x * u).round(),
            rect.y + (y * u).round(),
            (w * u).round(),
            (h * u).round(),
        )
    };
    let radius = (1.5 * u).max(1.0);
    for (i, opacity) in [0.4, 0.7, 1.0].into_iter().enumerate() {
        let step = i as f32;
        let (x, y) = (3.0 * step, 2.0 * step);
        if i > 0 {
            // The gap that separates it from the card behind.
            p.rounded_rect(at(x - 1.0, y - 1.0, 12.0, 14.0), radius + u, bg, 1.0);
        }
        p.rounded_rect(at(x, y, 10.0, 12.0), radius, bg.mix(color, opacity), 1.0);
    }
    // The ">_" on the front card, in the background color as if cut out.
    let style = TextStyle { font: FontKind::MonoBold, size: (9.0 * u).round(), color: bg };
    let chevron = at(7.0, 6.5, 4.6, 7.0);
    let glyph = chevron.centered(p.measure(">", style), p.line_height(style));
    p.text(glyph.x, glyph.y, ">", style);
    let cursor = at(11.0, 12.0, 3.0, 2.0);
    p.rect(cursor.x, cursor.y, cursor.w, cursor.h.max(1.0), bg);
}

/// The ">" badge of past commands in the history list.
pub fn terminal_badge(p: &mut Painter<'_>, rect: Rect, color: Rgb, ink: Rgb) {
    p.rounded_rect(rect, (rect.h * 0.22).round(), color, 0.85);
    let style = TextStyle { font: FontKind::MonoBold, size: (rect.h * 0.72).round(), color: ink };
    let at = rect.centered(p.measure(">", style), p.line_height(style));
    p.text(at.x, at.y, ">", style);
}

/// Draws `icon` centered in `rect`.
pub fn button_icon(p: &mut Painter<'_>, rect: Rect, icon: Icon, size: f32, color: Rgb) {
    if p.has_icons() {
        p.icon(rect, icon.glyph, size, color);
        return;
    }
    let text = icon.fallback.to_string();
    let style = TextStyle { font: FontKind::Ui, size: size * 1.6, color };
    let at = rect.centered(p.measure(&text, style), p.line_height(style));
    p.text(at.x, at.y, &text, style);
}

/// Which window edge or corner a pointer at `(x, y)` would resize, if any.
pub fn resize_direction(
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    border: f32,
) -> Option<ResizeDirection> {
    let left = x < border;
    let right = x >= width - border;
    let top = y < border;
    let bottom = y >= height - border;
    match (left, right, top, bottom) {
        (true, _, true, _) => Some(ResizeDirection::NorthWest),
        (_, true, true, _) => Some(ResizeDirection::NorthEast),
        (true, _, _, true) => Some(ResizeDirection::SouthWest),
        (_, true, _, true) => Some(ResizeDirection::SouthEast),
        (true, ..) => Some(ResizeDirection::West),
        (_, true, ..) => Some(ResizeDirection::East),
        (_, _, true, _) => Some(ResizeDirection::North),
        (_, _, _, true) => Some(ResizeDirection::South),
        _ => None,
    }
}

/// A notice floating at the top right of `area`: a bold `title`, such as
/// why the settings could not be used, and `detail`, clipped to fit.
pub fn paint_notice(
    p: &mut Painter<'_>,
    theme: &Theme,
    area: Rect,
    scale: f32,
    title: &str,
    detail: &str,
) {
    let s = |v: f32| (v * scale).round();
    let title_style =
        TextStyle { font: FontKind::UiBold, size: s(TITLE_FONT_SIZE), color: theme.foreground };
    let detail_style = TextStyle { font: FontKind::Ui, color: theme.muted, ..title_style };
    let (pad, gap, margin) = (s(12.0), s(8.0), s(12.0));

    let title_w = p.measure(title, title_style);
    let max_w = (area.w * 0.7).min(s(640.0));
    let detail_room = (max_w - 2.0 * pad - title_w - gap).max(0.0);
    let detail_w = p.measure(detail, detail_style).min(detail_room);
    let w = 2.0 * pad + title_w + gap + detail_w;
    let h = p.line_height(title_style) + s(16.0);
    let rect = Rect::new(area.x + area.w - w - margin, area.y + margin, w, h);
    if rect.x < area.x {
        return;
    }
    // A thin red border: the red box, then the inside over it.
    let border = s(1.0).max(1.0);
    p.rounded_rect(rect, s(6.0), theme.danger, 1.0);
    let inside =
        Rect::new(rect.x + border, rect.y + border, rect.w - 2.0 * border, rect.h - 2.0 * border);
    p.rounded_rect(inside, s(6.0) - border, theme.error_background, 1.0);

    let y = rect.y + ((h - p.line_height(title_style)) / 2.0).round();
    let x = rect.x + pad;
    p.text(x, y, title, title_style);
    p.text_clipped(x + title_w + gap, y, detail, detail_style, detail_room);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_buttons_sit_at_the_right_edge() {
        let c = Chrome::layout(1000.0, 1.0, 2);
        assert_eq!(c.hit(999.0, 10.0), Some(ChromeHit::Close));
        assert_eq!(c.hit(1000.0 - 46.0 - 1.0, 10.0), Some(ChromeHit::Maximize));
        assert_eq!(c.hit(1000.0 - 92.0 - 1.0, 10.0), Some(ChromeHit::Minimize));
        assert_eq!(c.hit(1000.0 - 138.0 - 1.0, 10.0), Some(ChromeHit::Settings));
        assert_eq!(c.hit(1000.0 - 178.0 - 1.0, 10.0), Some(ChromeHit::Caption));
    }

    #[test]
    fn tabs_then_new_tab_then_caption() {
        let c = Chrome::layout(1000.0, 1.0, 2);
        assert_eq!(c.hit(10.0, 10.0), Some(ChromeHit::Sidebar));
        assert_eq!(c.hit(50.0, 10.0), Some(ChromeHit::Tab(0)));
        assert_eq!(c.hit(44.0 + 200.0 - 5.0, 10.0), Some(ChromeHit::CloseTab(0)));
        assert_eq!(c.hit(44.0 + 210.0, 10.0), Some(ChromeHit::Tab(1)));
        assert_eq!(c.hit(44.0 + 400.0 + 5.0, 10.0), Some(ChromeHit::NewTab));
        assert_eq!(c.hit(600.0, 10.0), Some(ChromeHit::Caption));
        assert_eq!(c.hit(600.0, 50.0), None, "below the title bar");
    }

    #[test]
    fn tabs_shrink_to_fit_but_not_below_minimum() {
        let c = Chrome::layout(800.0, 1.0, 10);
        let width = c.tabs[0].body.w;
        assert!((90.0..200.0).contains(&width), "width {width}");
    }

    #[test]
    fn layout_scales_with_display() {
        let c = Chrome::layout(2000.0, 2.0, 1);
        assert_eq!(c.height(), 80.0);
        assert_eq!(c.hit(2000.0 - 91.0, 10.0), Some(ChromeHit::Close));
    }

    #[test]
    fn resize_edges_and_corners() {
        let dir = |x, y| resize_direction(x, y, 100.0, 80.0, 6.0);
        assert_eq!(dir(1.0, 1.0), Some(ResizeDirection::NorthWest));
        assert_eq!(dir(99.0, 79.0), Some(ResizeDirection::SouthEast));
        assert_eq!(dir(50.0, 79.0), Some(ResizeDirection::South));
        assert_eq!(dir(0.0, 40.0), Some(ResizeDirection::West));
        assert_eq!(dir(50.0, 40.0), None);
    }
}
