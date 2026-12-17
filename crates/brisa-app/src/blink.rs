//! Blinking of the input box cursor, like Warp's: on and off every
//! [`PERIOD`], solid again after every key. After [`BLINK_FOR`] without
//! keys it stays on, so an idle window wakes up no more (0% CPU).

use std::time::{Duration, Instant};

/// Windows' default caret blink time.
pub const PERIOD: Duration = Duration::from_millis(530);
/// How long it blinks after the last key.
pub const BLINK_FOR: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, Copy)]
pub struct Blink {
    /// Last key (or focus change): the cursor is on from here.
    since: Instant,
}

impl Blink {
    pub fn new(now: Instant) -> Self {
        Self { since: now }
    }

    /// Shows the cursor solid and starts blinking again.
    pub fn reset(&mut self, now: Instant) {
        self.since = now;
    }

    pub fn visible(&self, now: Instant) -> bool {
        let elapsed = now.saturating_duration_since(self.since);
        elapsed >= BLINK_FOR || (elapsed.as_millis() / PERIOD.as_millis()).is_multiple_of(2)
    }

    /// When the cursor next turns on or off, if it still blinks.
    pub fn next_change(&self, now: Instant) -> Option<Instant> {
        let elapsed = now.saturating_duration_since(self.since);
        if elapsed >= BLINK_FOR {
            return None;
        }
        let periods = u32::try_from(elapsed.as_millis() / PERIOD.as_millis()).ok()? + 1;
        Some(self.since + PERIOD * periods)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blinks_on_and_off_then_stays_on() {
        let t0 = Instant::now();
        let blink = Blink::new(t0);
        assert!(blink.visible(t0));
        assert!(!blink.visible(t0 + PERIOD));
        assert!(blink.visible(t0 + PERIOD * 2));
        assert_eq!(blink.next_change(t0 + PERIOD / 2), Some(t0 + PERIOD));
        assert!(blink.visible(t0 + BLINK_FOR));
        assert_eq!(blink.next_change(t0 + BLINK_FOR), None, "idle: no more wake-ups");
    }

    #[test]
    fn a_key_shows_it_solid_again() {
        let t0 = Instant::now();
        let mut blink = Blink::new(t0);
        blink.reset(t0 + PERIOD + Duration::from_millis(10));
        assert!(blink.visible(t0 + PERIOD + Duration::from_millis(20)));
    }
}
