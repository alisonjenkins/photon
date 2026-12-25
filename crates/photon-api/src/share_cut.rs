//! Sharing only a part of a monitor or window.
//!
//! The user shares a source as usual and marks a part of it. Everyone else sees that part and
//! nothing around it: the rest is cut away on this device, before the picture is encoded. A
//! share started for a part of a source sends neither picture nor sound until the part is
//! marked.

use crate::share_zoom::Point;

/// Edges are kept in this many steps across the picture, so that a part can be compared.
const STEPS: f32 = 10_000.0;
/// The least width and height of a part, in steps: a twentieth of the picture.
const LEAST: u16 = 500;

/// A part of a shared picture, wherever and whatever size the picture is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SharePart {
    left: u16,
    top: u16,
    right: u16,
    bottom: u16,
}

impl SharePart {
    pub const LEFT_HALF: Self = Self {
        left: 0,
        top: 0,
        right: 5_000,
        bottom: 10_000,
    };
    pub const RIGHT_HALF: Self = Self {
        left: 5_000,
        top: 0,
        right: 10_000,
        bottom: 10_000,
    };

    /// The part with corners `a` and `b`, which are 0 to 1 across the picture, in any order;
    /// `None` when it is too small to be meant.
    #[must_use]
    pub fn between(a: Point, b: Point) -> Option<Self> {
        let (left, right) = ordered(step(a.x), step(b.x));
        let (top, bottom) = ordered(step(a.y), step(b.y));
        let enough = |from: u16, to: u16| to.saturating_sub(from) >= LEAST;
        (enough(left, right) && enough(top, bottom)).then_some(Self {
            left,
            top,
            right,
            bottom,
        })
    }

    /// The top left corner, 0 to 1 across the picture.
    #[must_use]
    pub fn start(&self) -> Point {
        Point::new(share_of(self.left), share_of(self.top))
    }

    /// The bottom right corner, 0 to 1 across the picture.
    #[must_use]
    pub fn end(&self) -> Point {
        Point::new(share_of(self.right), share_of(self.bottom))
    }
}

const fn ordered(a: u16, b: u16) -> (u16, u16) {
    if a <= b { (a, b) } else { (b, a) }
}

#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a value from 0 to STEPS fits, and a float to integer cast saturates"
)]
fn step(at: f32) -> u16 {
    (at.clamp(0.0, 1.0) * STEPS).round() as u16
}

fn share_of(step: u16) -> f32 {
    f32::from(step) / STEPS
}

/// What of the captured source goes out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ShareSends {
    /// Neither picture nor sound: a part is wanted and none has been marked yet.
    Nothing,
    #[default]
    Whole,
    Part(SharePart),
}

/// What goes out of the live share, and whether the user is marking another part. What is sent
/// stays as it is while they do, and this user's own view of the share shows the whole source.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ShareCut {
    pub sends: ShareSends,
    pub choosing: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_is_the_same_whichever_corner_it_is_drawn_from() {
        let (a, b) = (Point::new(0.75, 0.2), Point::new(0.25, 0.9));
        let part = SharePart::between(a, b);
        assert_eq!(part, SharePart::between(b, a));
        let corners = part.map(|part| (part.start(), part.end()));
        assert_eq!(
            corners,
            Some((Point::new(0.25, 0.2), Point::new(0.75, 0.9)))
        );
    }

    #[test]
    fn a_part_ends_at_the_pictures_edge() {
        let part = SharePart::between(Point::new(-3.0, -1.0), Point::new(0.5, 7.0));
        assert_eq!(part, Some(SharePart::LEFT_HALF));
    }

    #[test]
    fn a_click_is_not_a_part() {
        let at = Point::new(0.5, 0.5);
        assert_eq!(SharePart::between(at, at), None);
        assert_eq!(SharePart::between(at, Point::new(0.9, 0.52)), None);
        assert_eq!(SharePart::between(at, Point::new(0.52, 0.9)), None);
        assert!(SharePart::between(at, Point::new(0.56, 0.56)).is_some());
    }
}
