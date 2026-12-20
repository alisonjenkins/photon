//! When a watch party's controls step aside: the rest rule every frontend shares.
//!
//! While a screen is watched, the call bar and the pointer hide once the mouse has rested for
//! [`CALM_AFTER`]. Any input brings them back. photon-core applies it to the main window's
//! `WatchVm`; a GUI applies it to windows of its own, such as a popped-out screen.

use std::time::Duration;

/// How long the mouse rests before the controls hide.
pub const CALM_AFTER: Duration = Duration::from_secs(2);

/// Whether the controls are hidden `rested` after the last input, and if not, how long until
/// they are: never out of a watch party.
#[must_use]
pub fn calm(watching: bool, rested: Duration) -> (bool, Option<Duration>) {
    if !watching {
        return (false, None);
    }
    CALM_AFTER
        .checked_sub(rested)
        .filter(|left| !left.is_zero())
        .map_or((true, None), |left| (false, Some(left)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outside_a_watch_party_the_controls_never_hide() {
        assert_eq!(calm(false, Duration::from_mins(1)), (false, None));
    }

    #[test]
    fn the_controls_hide_once_the_rest_reaches_the_limit() {
        assert_eq!(calm(true, CALM_AFTER), (true, None));
        assert_eq!(
            calm(true, CALM_AFTER.saturating_add(Duration::from_secs(5))),
            (true, None)
        );
    }

    #[test]
    fn before_the_limit_the_time_left_is_given() {
        let left = Duration::from_millis(500);
        assert_eq!(
            calm(true, CALM_AFTER.saturating_sub(left)),
            (false, Some(left))
        );
        assert_eq!(calm(true, Duration::ZERO), (false, Some(CALM_AFTER)));
    }
}
