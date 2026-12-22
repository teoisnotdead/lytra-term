//! The edges of a window without the system's frame.

use winit::window::ResizeDirection;

/// Width of the invisible resize border around the window.
pub const RESIZE_BORDER: f32 = 6.0;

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

#[cfg(test)]
mod tests {
    use super::*;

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
