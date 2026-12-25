//! Where a shared monitor is among all of them.
//!
//! A virtual pointer is moved across the whole desktop, so a place on one monitor has to be
//! turned into one on the rectangle around them all.

use photon_screen::share::MonitorPlace;
use photon_types::screen_act::ACROSS;

/// One monitor on the desktop, in its coordinates.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Monitor {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// Which of `monitors` is at `place`; `None` unless that is certain, because the wrong one
/// would be controlled by somebody who does not see it.
pub fn shared(monitors: &[Monitor], place: MonitorPlace) -> Option<Monitor> {
    let fits = |monitor: &&Monitor| {
        place.at.is_none_or(|at| at == (monitor.x, monitor.y))
            && (place.at.is_some()
                || place
                    .size
                    .is_none_or(|size| size == (monitor.width, monitor.height)))
    };
    let mut found = monitors.iter().filter(fits);
    let monitor = found.next().copied()?;
    let usable = monitor.width > 0 && monitor.height > 0;
    (found.next().is_none() && usable).then_some(monitor)
}

/// How places on one monitor lie on the desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Across {
    /// The monitor's left and top edge, from the desktop's.
    from: (i64, i64),
    /// The furthest pixel of the monitor from that edge.
    last: (i64, i64),
    whole: (i64, i64),
}

impl Across {
    /// `monitor`, which is one of `monitors`.
    pub fn of(monitor: Monitor, monitors: &[Monitor]) -> Self {
        let edge = |at: i32, side: i32| i64::from(at).saturating_add(i64::from(side));
        let around = |start: fn(&Monitor) -> i32, side: fn(&Monitor) -> i32| {
            let shown = || {
                monitors
                    .iter()
                    .filter(|other| other.width > 0 && other.height > 0)
            };
            let first = shown()
                .map(|other| i64::from(start(other)))
                .min()
                .unwrap_or(0);
            let last = shown()
                .map(|other| edge(start(other), side(other)))
                .max()
                .unwrap_or(0);
            (first, last.saturating_sub(first))
        };
        let (left, width) = around(|monitor| monitor.x, |monitor| monitor.width);
        let (top, height) = around(|monitor| monitor.y, |monitor| monitor.height);
        Self {
            from: (
                i64::from(monitor.x).saturating_sub(left),
                i64::from(monitor.y).saturating_sub(top),
            ),
            last: (
                i64::from(monitor.width).saturating_sub(1),
                i64::from(monitor.height).saturating_sub(1),
            ),
            whole: (width, height),
        }
    }

    /// Where `x` and `y` of the monitor are on the desktop: across, down, and how wide and
    /// high it is, all in steps of a [`STEPS`]th pixel.
    pub fn at(&self, x: u16, y: u16) -> [u32; 4] {
        let steps = |pixels: i64| u32::try_from(pixels.saturating_mul(STEPS)).unwrap_or(u32::MAX);
        let along = |place: u16, from: i64, last: i64| {
            let on = i64::from(place.min(ACROSS)).saturating_mul(last.saturating_mul(STEPS));
            let on = on.checked_div(i64::from(ACROSS)).unwrap_or(0);
            u32::try_from(from.saturating_mul(STEPS).saturating_add(on)).unwrap_or(0)
        };
        [
            along(x, self.from.0, self.last.0),
            along(y, self.from.1, self.last.1),
            steps(self.whole.0),
            steps(self.whole.1),
        ]
    }
}

/// Parts of a pixel a place is told in.
const STEPS: i64 = 16;

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT: Monitor = Monitor {
        x: -1920,
        y: 0,
        width: 1920,
        height: 1080,
    };
    const MAIN: Monitor = Monitor {
        x: 0,
        y: 0,
        width: 5120,
        height: 1440,
    };
    const OFF: Monitor = Monitor {
        x: 9000,
        y: 0,
        width: 0,
        height: 0,
    };
    const TWIN: Monitor = Monitor {
        x: 5120,
        y: 0,
        width: 1920,
        height: 1080,
    };

    fn place(at: Option<(i32, i32)>, size: Option<(i32, i32)>) -> MonitorPlace {
        MonitorPlace { at, size }
    }

    #[test]
    fn a_monitor_is_found_by_where_it_is_or_else_by_its_size_if_only_one_has_it() {
        let all = [LEFT, MAIN, TWIN];
        assert_eq!(shared(&all, place(Some((0, 0)), None)), Some(MAIN));
        assert_eq!(
            shared(&all, place(Some((5120, 0)), Some((1, 1)))),
            Some(TWIN)
        );
        assert_eq!(shared(&all, place(Some((7, 7)), Some((5120, 1440)))), None);
        assert_eq!(shared(&all, place(None, Some((5120, 1440)))), Some(MAIN));
        assert_eq!(
            shared(&all, place(None, Some((1920, 1080)))),
            None,
            "either of two"
        );
        assert_eq!(shared(&all, place(None, None)), None);
        assert_eq!(shared(&[MAIN], place(None, None)), Some(MAIN));
        assert_eq!(shared(&[OFF], place(None, None)), None);
    }

    #[test]
    fn a_place_on_the_monitor_never_leaves_it() {
        let across = Across::of(MAIN, &[LEFT, MAIN, TWIN, OFF]);
        let whole = [(1920 + 5120 + 1920) * 16, 1440 * 16];
        assert_eq!(across.at(0, 0), [1920 * 16, 0, whole[0], whole[1]]);
        let end = [(1920 + 5119) * 16, 1439 * 16, whole[0], whole[1]];
        assert_eq!(across.at(ACROSS, ACROSS), end);
        assert_eq!(across.at(u16::MAX, u16::MAX), end);
        let alone = Across::of(MAIN, &[MAIN]);
        assert_eq!(alone.at(5_000, 0), [5119 * 8, 0, 5120 * 16, 1440 * 16]);
    }
}
