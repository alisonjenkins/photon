//! How long to wait before starting a failed sync again.
//!
//! A sync that stopped with an error is restarted, waiting longer after each failure so a
//! homeserver that keeps refusing is not hammered. Every frontend restarts it the same way.

use std::time::Duration;

/// The longest wait between two restarts of a failed sync: long enough not to hammer a
/// homeserver that keeps refusing, short enough that a fixed one is noticed soon.
pub const MAX_RETRY_DELAY: Duration = Duration::from_secs(30);

/// The wait before the first restart; each later one doubles it, up to [`MAX_RETRY_DELAY`].
pub const FIRST_RETRY_DELAY: Duration = Duration::from_secs(1);

/// How long to wait before restart number `attempt` (counted from 0).
#[must_use]
pub fn retry_delay(attempt: u32) -> Duration {
    1_u32
        .checked_shl(attempt)
        .and_then(|factor| FIRST_RETRY_DELAY.checked_mul(factor))
        .map_or(MAX_RETRY_DELAY, |delay| delay.min(MAX_RETRY_DELAY))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_delay_doubles_up_to_a_cap() {
        let delays: Vec<u64> = (0..7)
            .map(|attempt| retry_delay(attempt).as_secs())
            .collect();
        assert_eq!(delays, [1, 2, 4, 8, 16, 30, 30]);
    }

    #[test]
    fn an_absurd_attempt_count_waits_the_cap_instead_of_overflowing() {
        assert_eq!(retry_delay(u32::MAX), MAX_RETRY_DELAY);
        assert_eq!(retry_delay(32), MAX_RETRY_DELAY);
    }
}
