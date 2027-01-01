//! When a call's connection to its SFU is given up and made anew.
//!
//! The transports only say what they see. What follows from it is decided here, so that it is the
//! same on every platform.

use std::time::Duration;

use photon_platform::call_media::{CallState, CallStats};

/// How long nothing may come on the media connections.
///
/// A `LiveKit` server lets go of a client it has not heard for 15 s. Up to then sound and
/// pictures go on by themselves as soon as the network is back, which is quicker than a new
/// connection; after that there is nothing left to go back to.
const MEDIA_SILENCE: Duration = Duration::from_secs(15);

/// How long the signalling connection may leave questions unanswered.
///
/// Longer than [`MEDIA_SILENCE`]: a new connection interrupts sound that may be fine, and on a
/// poor network a lost packet holds up signalling for many seconds while sound goes on.
const SIGNALLING_SILENCE: Duration = Duration::from_secs(30);

/// Whether the connection to the SFU `call` is about is of no more use.
pub fn is_over(call: &CallStats) -> bool {
    if call.state == CallState::Ended {
        return true;
    }
    let silence = call.silence;
    let over = silence.media >= MEDIA_SILENCE || silence.signalling >= SIGNALLING_SILENCE;
    if over {
        tracing::warn!(
            media_ms = silence.media.as_millis(),
            signalling_ms = silence.signalling.as_millis(),
            "the SFU has gone silent; giving the connection up"
        );
    }
    over
}

#[cfg(test)]
mod tests {
    use photon_platform::call_media::SfuSilence;

    use super::*;

    fn silent(media_ms: u64, signalling_ms: u64) -> bool {
        is_over(&CallStats {
            state: CallState::Connected,
            silence: SfuSilence {
                media: Duration::from_millis(media_ms),
                signalling: Duration::from_millis(signalling_ms),
            },
            ..CallStats::default()
        })
    }

    #[test]
    fn a_short_silence_is_waited_out() {
        assert!(!silent(0, 0));
        assert!(!silent(14_999, 29_999));
    }

    #[test]
    fn either_connection_ends_it_by_staying_silent() {
        assert!(silent(15_000, 0));
        assert!(silent(0, 30_000));
    }

    #[test]
    fn a_transport_that_says_it_ended_has() {
        for (state, over) in [
            (CallState::Connecting, false),
            (CallState::Connected, false),
            (CallState::Reconnecting, false),
            (CallState::Ended, true),
        ] {
            let call = CallStats {
                state,
                ..CallStats::default()
            };
            assert_eq!(is_over(&call), over, "{state:?}");
        }
    }
}
