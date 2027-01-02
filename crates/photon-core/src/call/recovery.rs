//! When a call's connection to its SFU is taken up again, and when it is given up and made anew.
//!
//! The transports only say what they see. What follows from it is decided here, so that it is the
//! same on every platform.
//!
//! Taking a connection up again keeps the participant, the tracks and the keys, and whatever
//! sound still comes goes on meanwhile. So it is tried early, and a new connection is made only
//! when the SFU refuses, or when it did not help.

use std::time::Duration;

use photon_platform::call_media::{CallState, CallStats, ResumeState};

/// How long nothing may come on the media connections before the connection is taken up again.
/// Something comes every 2 to 3 s on one that works.
const MEDIA_TROUBLE: Duration = Duration::from_secs(4);

/// How long the signalling connection may leave questions unanswered before it is replaced.
///
/// Longer than [`MEDIA_TROUBLE`]: on a poor network a lost packet holds up signalling for
/// seconds while sound goes on.
const SIGNALLING_TROUBLE: Duration = Duration::from_secs(10);

/// How long the media connections get to come back once the SFU has taken us back.
const AFTER_RESUME: Duration = Duration::from_secs(10);

/// How long media may stay away in all. A `LiveKit` server lets go of a client it has not heard
/// for about 20 s, and refuses to take it back from then on. Without an answer for longer than
/// this the SFU may be gone, and a new grant may name another. While only signalling is away
/// the call goes on, and a new session would end what works of it.
const GIVE_UP: Duration = Duration::from_secs(30);

/// How long nothing may come on the media connections of a transport that cannot resume.
///
/// Up to when the server lets go of us, sound and pictures go on by themselves as soon as the
/// network is back, which is quicker than a new connection; after that there is nothing left to
/// go back to.
const MEDIA_SILENCE: Duration = Duration::from_secs(15);

/// As [`MEDIA_SILENCE`] for the signalling connection. A new connection interrupts sound that
/// may be fine, so this is long.
const SIGNALLING_SILENCE: Duration = Duration::from_secs(30);

/// What to do about a connection now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Nothing,
    /// Ask the transport to take the connection up again.
    Resume,
    /// Give the session up and make a new one.
    Rebuild,
}

/// Looks after the connection of one media session. A new session gets a new one.
#[derive(Debug, Default)]
pub struct Recovery {
    /// Since when the connection has had trouble.
    trouble: Option<Duration>,
    /// When the SFU last took us back, if the trouble was not over since.
    resumed: Option<Duration>,
    /// How many times it had by the last look.
    done: u64,
    /// Media had stopped by the last look.
    media_gone: bool,
}

impl Recovery {
    /// Whether nothing is heard or seen for now, which the user should be told. Trouble that
    /// they do not notice, as with signalling alone, is not worth a word.
    pub const fn media_is_gone(&self) -> bool {
        self.media_gone
    }

    /// What to do at `now` about the connection that `call` is about. To be asked about once a
    /// second.
    pub fn look(&mut self, now: Duration, call: &CallStats) -> Step {
        if call.state == CallState::Ended {
            return Step::Rebuild;
        }
        match call.resuming.state {
            ResumeState::Unsupported => {
                return if is_over(call) { Step::Rebuild } else { Step::Nothing };
            }
            ResumeState::Refused => {
                tracing::warn!("the SFU does not take this session back; making a new one");
                return Step::Rebuild;
            }
            ResumeState::Ready | ResumeState::Running => {}
        }
        if call.resuming.done != self.done {
            self.done = call.resuming.done;
            self.resumed = Some(now);
        }
        // The transport says so as soon as the signalling connection is closed.
        let closed = call.state == CallState::Reconnecting;
        let silence = call.silence;
        self.media_gone = silence.media >= MEDIA_TROUBLE;
        if !closed && silence.media < MEDIA_TROUBLE && silence.signalling < SIGNALLING_TROUBLE {
            if let Some(since) = self.trouble.take() {
                let lasted = now.saturating_sub(since);
                tracing::info!(lasted_ms = lasted.as_millis(), "the connection to the SFU is back");
            }
            self.resumed = None;
            return Step::Nothing;
        }
        let since = *self.trouble.get_or_insert(now);
        let resumed_for = self.resumed.map(|at| now.saturating_sub(at));
        let step = if silence.media.min(now.saturating_sub(since)) >= GIVE_UP {
            Step::Rebuild
        } else if call.resuming.state == ResumeState::Running {
            Step::Nothing
        } else {
            match resumed_for {
                Some(elapsed) if !closed && elapsed < AFTER_RESUME => Step::Nothing,
                // The SFU hears us over signalling and media does not get through.
                Some(_) if !closed => Step::Rebuild,
                _ => Step::Resume,
            }
        };
        if step != Step::Nothing {
            tracing::warn!(
                ?step,
                closed,
                media_ms = silence.media.as_millis(),
                signalling_ms = silence.signalling.as_millis(),
                "the connection to the SFU has trouble"
            );
        }
        step
    }

    /// What to do at `now` as the host's network changed: the connection may look alive and
    /// carry nothing any more.
    pub fn network_changed(&mut self, now: Duration, call: &CallStats) -> Step {
        let usable = call.state != CallState::Ended
            && matches!(
                call.resuming.state,
                ResumeState::Ready | ResumeState::Running
            );
        if !usable {
            return Step::Rebuild;
        }
        // What went before was another network's trouble.
        self.trouble = Some(now);
        self.resumed = None;
        self.done = call.resuming.done;
        Step::Resume
    }
}

/// Whether the connection `call` is about is of no more use to a transport that cannot resume.
fn is_over(call: &CallStats) -> bool {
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
    use photon_platform::call_media::{Resuming, SfuSilence};

    use super::*;

    fn secs(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    fn silent(media_ms: u64, signalling_ms: u64) -> CallStats {
        CallStats {
            state: CallState::Connected,
            silence: SfuSilence {
                media: Duration::from_millis(media_ms),
                signalling: Duration::from_millis(signalling_ms),
            },
            ..CallStats::default()
        }
    }

    /// `call` over a transport that can resume, where that is `state` and worked `done` times.
    fn resuming(call: CallStats, state: ResumeState, done: u64) -> CallStats {
        CallStats {
            resuming: Resuming { state, done },
            ..call
        }
    }

    fn ready(call: CallStats) -> CallStats {
        resuming(call, ResumeState::Ready, 0)
    }

    fn closed() -> CallStats {
        CallStats {
            state: CallState::Reconnecting,
            ..CallStats::default()
        }
    }

    fn first_look(call: &CallStats) -> Step {
        Recovery::default().look(secs(100), call)
    }

    #[test]
    fn a_transport_that_cannot_resume_waits_a_short_silence_out() {
        assert_eq!(first_look(&silent(0, 0)), Step::Nothing);
        assert_eq!(first_look(&silent(14_999, 29_999)), Step::Nothing);
        assert_eq!(first_look(&silent(15_000, 0)), Step::Rebuild);
        assert_eq!(first_look(&silent(0, 30_000)), Step::Rebuild);
    }

    #[test]
    fn a_transport_that_says_it_ended_has() {
        for (state, step) in [
            (CallState::Connecting, Step::Nothing),
            (CallState::Connected, Step::Nothing),
            (CallState::Reconnecting, Step::Nothing),
            (CallState::Ended, Step::Rebuild),
        ] {
            let call = CallStats {
                state,
                ..CallStats::default()
            };
            assert_eq!(first_look(&call), step, "{state:?}");
        }
        let ended = CallStats {
            state: CallState::Ended,
            ..CallStats::default()
        };
        assert_eq!(first_look(&ready(ended)), Step::Rebuild);
    }

    #[test]
    fn either_connections_silence_has_it_taken_up_again() {
        assert_eq!(first_look(&ready(silent(3_999, 9_999))), Step::Nothing);
        assert_eq!(first_look(&ready(silent(4_000, 0))), Step::Resume);
        assert_eq!(first_look(&ready(silent(0, 10_000))), Step::Resume);
    }

    #[test]
    fn only_missing_media_is_worth_telling() {
        let mut recovery = Recovery::default();
        for (call, gone) in [
            (closed(), false),
            (silent(0, 60_000), false),
            (silent(4_000, 0), true),
            (silent(0, 0), false),
        ] {
            recovery.look(secs(0), &ready(call));
            assert_eq!(recovery.media_is_gone(), gone, "{call:?}");
        }
    }

    #[test]
    fn a_closed_signalling_connection_is_taken_up_again_at_once() {
        assert_eq!(first_look(&ready(closed())), Step::Resume);
    }

    #[test]
    fn a_try_is_left_to_run_and_followed_by_another() {
        let mut recovery = Recovery::default();
        let dead = silent(5_000, 5_000);
        assert_eq!(recovery.look(secs(0), &ready(dead)), Step::Resume);
        let running = resuming(dead, ResumeState::Running, 0);
        assert_eq!(recovery.look(secs(1), &running), Step::Nothing);
        assert_eq!(recovery.look(secs(5), &ready(dead)), Step::Resume);
    }

    #[test]
    fn a_refusal_needs_a_new_session() {
        let refused = resuming(silent(0, 0), ResumeState::Refused, 0);
        assert_eq!(first_look(&refused), Step::Rebuild);
    }

    #[test]
    fn media_that_stays_silent_after_a_resume_needs_a_new_session() {
        let mut recovery = Recovery::default();
        let dead = silent(5_000, 0);
        recovery.look(secs(0), &ready(dead));
        let resumed = resuming(dead, ResumeState::Ready, 1);
        assert_eq!(recovery.look(secs(2), &resumed), Step::Nothing);
        assert_eq!(recovery.look(secs(11), &resumed), Step::Nothing);
        assert_eq!(recovery.look(secs(12), &resumed), Step::Rebuild);
    }

    #[test]
    fn a_connection_that_closes_again_after_a_resume_is_taken_up_again() {
        let mut recovery = Recovery::default();
        recovery.look(secs(0), &ready(closed()));
        let resumed = resuming(closed(), ResumeState::Ready, 1);
        assert_eq!(recovery.look(secs(2), &resumed), Step::Resume);
    }

    #[test]
    fn trouble_that_was_over_does_not_count_for_the_next() {
        let mut recovery = Recovery::default();
        let dead = silent(5_000, 0);
        recovery.look(secs(0), &ready(dead));
        let well = resuming(silent(0, 0), ResumeState::Ready, 1);
        assert_eq!(recovery.look(secs(2), &well), Step::Nothing);
        let again = resuming(dead, ResumeState::Ready, 1);
        assert_eq!(recovery.look(secs(40), &again), Step::Resume);
    }

    #[test]
    fn media_that_stays_away_needs_a_new_session() {
        let mut recovery = Recovery::default();
        recovery.look(secs(0), &ready(silent(5_000, 5_000)));
        let later = ready(silent(29_999, 34_000));
        assert_eq!(recovery.look(secs(30), &later), Step::Resume);
        let running = resuming(silent(30_000, 35_000), ResumeState::Running, 0);
        assert_eq!(recovery.look(secs(30), &running), Step::Rebuild);
    }

    #[test]
    fn sound_that_still_comes_is_kept_while_signalling_is_away() {
        let mut recovery = Recovery::default();
        for call in [ready(silent(500, 100_000)), ready(closed())] {
            assert_eq!(recovery.look(secs(0), &call), Step::Resume);
            assert_eq!(recovery.look(secs(100), &call), Step::Resume);
        }
    }

    #[test]
    fn a_network_change_resumes_a_connection_that_still_looks_well() {
        let mut recovery = Recovery::default();
        for (state, step) in [
            (ResumeState::Unsupported, Step::Rebuild),
            (ResumeState::Refused, Step::Rebuild),
            (ResumeState::Ready, Step::Resume),
            (ResumeState::Running, Step::Resume),
        ] {
            let call = resuming(silent(0, 0), state, 3);
            assert_eq!(recovery.network_changed(secs(1), &call), step, "{state:?}");
        }
    }

    #[test]
    fn a_network_change_starts_the_wait_over() {
        let mut recovery = Recovery::default();
        recovery.look(secs(0), &ready(silent(5_000, 5_000)));
        let dead = ready(silent(35_000, 35_000));
        recovery.network_changed(secs(29), &dead);
        assert_eq!(recovery.look(secs(31), &dead), Step::Resume);
    }
}
