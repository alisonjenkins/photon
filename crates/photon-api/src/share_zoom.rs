//! Zooming in on a watched screen share, to read small text on it.
//!
//! [`ShareZoom`] says which part of the watched picture fills its tile: all of it at 1×, a
//! smaller window into it when zoomed in. The window is in the picture's own coordinates, 0 to
//! 1 from the top left, and never leaves the picture. Zooming keeps the point under the pointer
//! where it is, and panning moves by a share of what is in view, so a wheel notch feels the
//! same at any zoom. Every GUI uses this geometry, so the zoom feels the same in each.

#![allow(
    clippy::arithmetic_side_effects,
    reason = "f32 geometry has no overflow to guard"
)]
#![allow(
    clippy::suboptimal_flops,
    reason = "a fused multiply-add changes nothing a pixel shows"
)]

/// The most a share is magnified.
pub const MAX_ZOOM: f32 = 8.0;
/// How much one wheel notch, or one press of + or −, zooms by.
pub const ZOOM_STEP: f32 = 1.25;
/// How far one wheel notch pans, as a share of what is in view.
pub const PAN_STEP: f32 = 0.1;

/// A point, or an amount along each axis, in the picture's coordinates from the top left.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Point {
    /// Across, from the left.
    pub x: f32,
    /// Down, from the top.
    pub y: f32,
}

impl Point {
    /// The top left corner.
    pub const ZERO: Self = Self::new(0.0, 0.0);
    /// The bottom right corner of the picture.
    pub const ONE: Self = Self::new(1.0, 1.0);
    /// The middle of the picture.
    pub const MIDDLE: Self = Self::new(0.5, 0.5);

    /// The point `x` across and `y` down.
    #[must_use]
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    const fn both(v: f32) -> Self {
        Self::new(v, v)
    }

    const fn clamp(self, lo: Self, hi: Self) -> Self {
        Self::new(self.x.clamp(lo.x, hi.x), self.y.clamp(lo.y, hi.y))
    }
}

/// The part of the picture in view: its top left and bottom right, from 0 to 1 across it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    /// The top left corner.
    pub min: Point,
    /// The bottom right corner.
    pub max: Point,
}

impl View {
    /// The whole picture.
    pub const WHOLE: Self = Self {
        min: Point::ZERO,
        max: Point::ONE,
    };

    /// How much of the picture is in view across and down.
    #[must_use]
    pub fn size(&self) -> Point {
        Point::new(self.max.x - self.min.x, self.max.y - self.min.y)
    }

    /// The middle of what is in view.
    #[must_use]
    pub const fn centre(&self) -> Point {
        Point::new(
            self.min.x.midpoint(self.max.x),
            self.min.y.midpoint(self.max.y),
        )
    }
}

/// The part of the watched share shown.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShareZoom {
    /// How many times larger than fitted the picture is drawn: 1 to [`MAX_ZOOM`].
    pub scale: f32,
    /// The middle of the part in view, in the picture's coordinates from the top left.
    pub centre: Point,
}

impl Default for ShareZoom {
    fn default() -> Self {
        Self::FIT
    }
}

impl ShareZoom {
    /// The whole picture, as it is before any zoom.
    pub const FIT: Self = Self {
        scale: 1.0,
        centre: Point::MIDDLE,
    };

    /// The part of the picture in view, kept inside it.
    #[must_use]
    pub fn view(&self) -> View {
        let size = 1.0 / self.scale.clamp(1.0, MAX_ZOOM);
        let half = size / 2.0;
        let centre = self
            .centre
            .clamp(Point::both(half), Point::both(1.0 - half));
        View {
            min: Point::new(centre.x - half, centre.y - half),
            max: Point::new(centre.x + half, centre.y + half),
        }
    }

    /// Zoomed by `factor` about `at`, a point in the tile from 0 to 1 across it, which stays
    /// over the same part of the picture.
    #[must_use]
    pub fn zoomed(&self, factor: f32, at: Point) -> Self {
        let view = self.view();
        let at = at.clamp(Point::ZERO, Point::ONE);
        let shown = view.size();
        let point = Point::new(view.min.x + at.x * shown.x, view.min.y + at.y * shown.y);
        let scale = (self.scale * factor).clamp(1.0, MAX_ZOOM);
        let size = 1.0 / scale;
        Self {
            scale,
            centre: Point::new(
                point.x - at.x * size + size / 2.0,
                point.y - at.y * size + size / 2.0,
            ),
        }
        .kept_inside()
    }

    /// Moved by `by`, in shares of what is in view: positive goes right and down.
    #[must_use]
    pub fn panned(&self, by: Point) -> Self {
        let view = self.view();
        let (centre, size) = (view.centre(), view.size());
        Self {
            scale: self.scale,
            centre: Point::new(centre.x + by.x * size.x, centre.y + by.y * size.y),
        }
        .kept_inside()
    }

    /// Whether any zoom is on.
    #[must_use]
    pub fn is_zoomed(&self) -> bool {
        self.scale > 1.0
    }

    /// The same zoom with its centre moved so the view is inside the picture.
    fn kept_inside(self) -> Self {
        Self {
            scale: self.scale.clamp(1.0, MAX_ZOOM),
            centre: self.view().centre(),
        }
    }

    /// The scale as a share of the slider, 0 at 1× to 1 at [`MAX_ZOOM`], evenly per doubling.
    #[must_use]
    pub fn slider(&self) -> f32 {
        self.scale
            .clamp(1.0, MAX_ZOOM)
            .log(MAX_ZOOM)
            .clamp(0.0, 1.0)
    }

    /// The zoom at `share` along the slider, about the middle of the view.
    #[must_use]
    pub fn at_slider(&self, share: f32) -> Self {
        let scale = MAX_ZOOM.powf(share.clamp(0.0, 1.0));
        self.zoomed(scale / self.scale.max(1.0), Point::MIDDLE)
    }

    /// What one wheel move does: `at` is the pointer in the picture's tile, 0 to 1. Ctrl zooms
    /// about the pointer; otherwise, while zoomed, the wheel pans up and down and Shift pans
    /// sideways.
    #[must_use]
    pub fn wheel(&self, notches: f32, at: Point, (ctrl, shift): (bool, bool)) -> Self {
        if ctrl {
            return self.zoomed(ZOOM_STEP.powf(notches), at);
        }
        if !self.is_zoomed() {
            return *self;
        }
        // A wheel turned away from the user (positive) moves the view up, as a page scrolls.
        let by = -notches * PAN_STEP;
        self.panned(if shift {
            Point::new(by, 0.0)
        } else {
            Point::new(0.0, by)
        })
    }

    /// One step in, about the middle: what + and the bar's + do.
    #[must_use]
    pub fn zoomed_in(&self) -> Self {
        self.zoomed(ZOOM_STEP, Point::MIDDLE)
    }

    /// One step out, about the middle: what − and the bar's − do.
    #[must_use]
    pub fn zoomed_out(&self) -> Self {
        self.zoomed(ZOOM_STEP.recip(), Point::MIDDLE)
    }

    /// The label the zoom bar gives this zoom: its scale as a percentage.
    #[must_use]
    pub fn percent_label(&self) -> String {
        let percent = (self.scale * 100.0).round();
        format!("{percent:.0}%")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Point, b: Point) -> bool {
        (a.x - b.x).abs() < 1e-5 && (a.y - b.y).abs() < 1e-5
    }

    #[test]
    fn fitted_the_whole_picture_is_in_view() {
        assert_eq!(ShareZoom::FIT.view(), View::WHOLE);
        assert!(!ShareZoom::FIT.is_zoomed());
    }

    #[test]
    fn zooming_keeps_the_point_under_the_pointer() {
        let at = Point::new(0.25, 0.75);
        let zoomed = ShareZoom::FIT.zoomed(2.0, at);
        assert!((zoomed.scale - 2.0).abs() < 1e-6);
        let view = zoomed.view();
        assert!(close(view.size(), Point::new(0.5, 0.5)));
        let under = Point::new(
            view.min.x + at.x * view.size().x,
            view.min.y + at.y * view.size().y,
        );
        assert!(close(under, at), "{under:?}");
        // Again, from a zoomed view.
        let again = zoomed.zoomed(1.5, Point::MIDDLE);
        assert!(close(again.view().centre(), view.centre()));
    }

    #[test]
    fn the_view_never_leaves_the_picture() {
        let corner = ShareZoom::FIT.zoomed(4.0, Point::ZERO);
        assert!(close(corner.view().min, Point::ZERO));
        let far = corner.panned(Point::new(-5.0, -5.0));
        assert!(close(far.view().min, Point::ZERO));
        let other = corner.panned(Point::new(50.0, 50.0));
        assert!(close(other.view().max, Point::ONE));
    }

    #[test]
    fn zoom_stays_between_fit_and_the_most() {
        assert!((ShareZoom::FIT.zoomed(0.5, Point::ZERO).scale - 1.0).abs() < 1e-6);
        let most = ShareZoom::FIT.zoomed(100.0, Point::MIDDLE);
        assert!((most.scale - MAX_ZOOM).abs() < 1e-6);
    }

    #[test]
    fn panning_moves_by_a_share_of_the_view() {
        let zoomed = ShareZoom::FIT.zoomed(4.0, Point::MIDDLE);
        let moved = zoomed.panned(Point::new(0.0, PAN_STEP));
        let (now, before) = (moved.view().centre(), zoomed.view().centre());
        assert!(close(
            Point::new(now.x - before.x, now.y - before.y),
            Point::new(0.0, PAN_STEP * 0.25)
        ));
        let sideways = zoomed.panned(Point::new(PAN_STEP, 0.0)).view().centre();
        assert!(close(
            Point::new(sideways.x - before.x, sideways.y - before.y),
            Point::new(PAN_STEP * 0.25, 0.0)
        ));
        assert_eq!(
            ShareZoom::FIT.panned(Point::ONE),
            ShareZoom::FIT,
            "fitted, nowhere to go"
        );
    }

    #[test]
    fn the_slider_runs_evenly_per_doubling() {
        assert!(ShareZoom::FIT.slider().abs() < 1e-6);
        let two = ShareZoom::FIT.at_slider(1.0 / 3.0);
        assert!((two.scale - 2.0).abs() < 1e-4, "{}", two.scale);
        assert!((two.slider() - 1.0 / 3.0).abs() < 1e-4);
        assert!((ShareZoom::FIT.at_slider(1.0).slider() - 1.0).abs() < 1e-6);
        // The slider sets the scale, whatever the zoom was before.
        let from_four = ShareZoom::FIT
            .zoomed(4.0, Point::MIDDLE)
            .at_slider(1.0 / 3.0);
        assert!((from_four.scale - 2.0).abs() < 1e-4, "{}", from_four.scale);
    }

    #[test]
    fn ctrl_and_the_wheel_zoom_about_the_pointer() {
        let at = Point::new(0.2, 0.3);
        let zoomed = ShareZoom::FIT.wheel(1.0, at, (true, false));
        assert!((zoomed.scale - ZOOM_STEP).abs() < 1e-6);
        let view = zoomed.view();
        let under = Point::new(
            view.min.x + at.x * view.size().x,
            view.min.y + at.y * view.size().y,
        );
        assert!(close(under, at));
        let back = zoomed.wheel(-1.0, at, (true, false));
        assert!((back.scale - 1.0).abs() < 1e-5);
    }

    #[test]
    fn the_plain_wheel_pans_only_while_zoomed_and_shift_turns_it_sideways() {
        let middle = Point::MIDDLE;
        assert_eq!(
            ShareZoom::FIT.wheel(1.0, middle, (false, false)),
            ShareZoom::FIT
        );
        let zoomed = ShareZoom::FIT.zoomed(4.0, middle);
        let start = zoomed.view().centre();
        // One notch moves a pan step of the view, which is a quarter of the picture at 4x.
        let step = PAN_STEP * 0.25;
        let up = zoomed.wheel(1.0, middle, (false, false)).view().centre();
        assert!(close(up, Point::new(start.x, start.y - step)), "{up:?}");
        let left = zoomed.wheel(1.0, middle, (false, true)).view().centre();
        assert!(close(left, Point::new(start.x - step, start.y)), "{left:?}");
    }

    #[test]
    fn the_bar_reads_the_zoom_as_a_percentage() {
        assert_eq!(ShareZoom::FIT.percent_label(), "100%");
        let more = ShareZoom::FIT.zoomed(1.5, Point::MIDDLE);
        assert_eq!(more.percent_label(), "150%");
    }

    #[test]
    fn a_step_in_and_a_step_out_undo_each_other() {
        let one_in = ShareZoom::FIT.zoomed_in();
        assert!((one_in.scale - ZOOM_STEP).abs() < 1e-6, "{}", one_in.scale);
        let back = one_in.zoomed_out();
        assert!((back.scale - 1.0).abs() < 1e-5);
        let out_of_four = ShareZoom::FIT.zoomed(4.0, Point::MIDDLE).zoomed_out();
        assert!(
            (out_of_four.scale - 4.0 / ZOOM_STEP).abs() < 1e-5,
            "{}",
            out_of_four.scale
        );
    }
}
