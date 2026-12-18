//! The bubble that says what a button does, and its keys, when the pointer
//! rests on it.

use std::time::{Duration, Instant};

use lytra_term_config::Theme;
use lytra_term_core::Rect;
use lytra_term_render::{FontKind, Painter, TextStyle};

/// How long the pointer rests on a button before its bubble shows.
const DELAY: Duration = Duration::from_millis(400);

#[derive(Debug, Clone, PartialEq)]
pub struct Tip {
    /// The button it is about.
    pub anchor: Rect,
    pub label: String,
    /// Its shortcut, if it has one.
    pub keys: Option<&'static str>,
}

impl Tip {
    pub fn new(anchor: Rect, label: impl Into<String>, keys: Option<&'static str>) -> Self {
        Self { anchor, label: label.into(), keys }
    }

    /// Draws the bubble under its button, or above when there is no room.
    pub fn paint(&self, p: &mut Painter<'_>, theme: &Theme, window: Rect, scale: f32) {
        let s = |v: f32| (v * scale).round();
        // Light on dark, like Warp's: the theme's colors swapped, so it
        // stands out in any theme.
        let back = theme.foreground.mix(theme.background, 0.1);
        let label = TextStyle { font: FontKind::Ui, size: s(12.5), color: theme.background };
        // Smaller and fainter: the keys are the second thing to read.
        let faint = back.mix(theme.background, 0.6);
        let small = TextStyle { font: FontKind::Ui, size: s(11.0), color: faint };

        let (pad, gap) = (s(8.0), s(8.0));
        let keys_w = self.keys.map_or(0.0, |keys| gap + p.measure(keys, small).ceil());
        let most = (window.w - 2.0 * s(4.0) - 2.0 * pad - keys_w).max(0.0);
        let label_w = p.measure(&self.label, label).ceil().min(most);
        let size = (label_w + keys_w + 2.0 * pad, p.line_height(label) + s(10.0));
        let bubble = place(self.anchor, size, window, s(4.0));

        p.rounded_rect(bubble, s(5.0), back, 1.0);
        let x = bubble.x + pad;
        let y = bubble.y + ((bubble.h - p.line_height(label)) / 2.0).round();
        p.text_clipped(x, y, &self.label, label, label_w);
        if let Some(keys) = self.keys {
            let y = bubble.y + ((bubble.h - p.line_height(small)) / 2.0).round();
            p.text(x + label_w + gap, y, keys, small);
        }
    }
}

/// Where a bubble of `size` goes for `anchor`, inside `window`.
fn place(anchor: Rect, (w, h): (f32, f32), window: Rect, margin: f32) -> Rect {
    let right = window.x + window.w - margin - w;
    let x = anchor.x.min(right).max(window.x + margin);
    let below = anchor.y + anchor.h + margin;
    let y = if below + h > window.y + window.h { anchor.y - margin - h } else { below };
    Rect::new(x, y, w, h)
}

/// Decides when the bubble shows.
#[derive(Debug, Default)]
pub struct Rest {
    /// The button under the pointer and when its bubble shows; no time once
    /// the button was used.
    on: Option<(Rect, Option<Instant>)>,
}

impl Rest {
    /// The pointer is now on the button at `anchor`, or on none.
    pub fn moved(&mut self, anchor: Option<Rect>, now: Instant) {
        match (anchor, self.on) {
            (Some(anchor), Some((on, _))) if on == anchor => {}
            // From one button to the next the bubble follows at once.
            (Some(anchor), _) => {
                let at = if self.shows(now) { now } else { now + DELAY };
                self.on = Some((anchor, Some(at)));
            }
            (None, _) => self.on = None,
        }
    }

    /// A click or a key: no bubble until the pointer goes to another button.
    pub fn dismiss(&mut self) {
        if let Some((_, at)) = &mut self.on {
            *at = None;
        }
    }

    pub fn shows(&self, now: Instant) -> bool {
        matches!(self.on, Some((_, Some(at))) if at <= now)
    }

    /// Whether the bubble of the button at `anchor` shows.
    pub fn shows_on(&self, anchor: Rect, now: Instant) -> bool {
        self.shows(now) && self.on.is_some_and(|(on, _)| on == anchor)
    }

    /// When the bubble will show, if it is still to come.
    pub fn next_change(&self, now: Instant) -> Option<Instant> {
        self.on.and_then(|(_, at)| at).filter(|&at| at > now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Rect = Rect::new(0.0, 0.0, 400.0, 300.0);

    #[test]
    fn the_bubble_stays_in_the_window() {
        let at = |x, y| place(Rect::new(x, y, 20.0, 20.0), (100.0, 24.0), WINDOW, 4.0);
        assert_eq!(at(50.0, 40.0), Rect::new(50.0, 64.0, 100.0, 24.0), "under the button");
        assert_eq!(at(380.0, 40.0).x, 296.0, "not past the right edge");
        assert_eq!(at(0.0, 40.0).x, 4.0);
        assert_eq!(at(50.0, 275.0).y, 247.0, "above at the bottom");
    }

    #[test]
    fn shows_after_a_rest_and_hides_when_used() {
        let (a, b) = (Rect::new(0.0, 0.0, 9.0, 9.0), Rect::new(9.0, 0.0, 9.0, 9.0));
        let start = Instant::now();
        let later = start + DELAY;
        let mut rest = Rest::default();
        rest.moved(Some(a), start);
        assert!(!rest.shows(start));
        assert_eq!(rest.next_change(start), Some(later));
        rest.moved(Some(a), start + DELAY / 2);
        assert!(rest.shows(later), "moving inside the button does not restart it");
        assert_eq!(rest.next_change(later), None);

        rest.moved(Some(b), later);
        assert!(rest.shows(later), "the next button at once");
        rest.dismiss();
        rest.moved(Some(b), later + DELAY);
        assert!(!rest.shows(later + DELAY * 2), "used: nothing more to say");
        rest.moved(None, later);
        assert!(!rest.shows(later + DELAY));
    }
}
