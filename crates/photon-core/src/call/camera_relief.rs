//! Receives less of the others' cameras while more is sent to this device than its connection
//! takes, so that voice gets through.
//!
//! What does not fit gets lost on the way, voice as much as pictures. Nobody else notices: the
//! media server goes on sending, and rates the connection as good. So this device looks at what
//! it loses itself ([`CameraRelief::follow`]) and asks for the smallest cameras, and for none if
//! that is not enough. Once nothing much is lost for a while it asks for more again, one step at
//! a time, and waits longer each time that was too much.
//!
//! With one other person it asks for none at once. Their camera is sent in one size only, and the
//! media server takes about ten seconds to have them send another, during which the large one
//! would go on drowning the voice.
//!
//! Some connections lose as much however little is sent. There it gives the cameras back.
//!
//! What somebody's own connection loses on the way to the media server is missing here too. The
//! server does see that, and rates their connection ([`WeakLinks`]), so they are left out of
//! account. The rating can come later than the loss, and then their cameras are given back.
//!
//! When the connection was gone for a moment, all that was sent meanwhile is missing from the
//! next report of each track, and from that one alone. So a loss counts from its second report.

use std::time::Duration;

use photon_platform::call_media::InboundTrackStats;
use photon_platform::call_media::ParticipantId;
use photon_platform::call_media::TrackKind;

use super::weak_links::WeakLinks;

/// The loss in percent from which the connection counts as overrun. Ordinary bad Wi-Fi loses
/// up to about 5%, which smaller pictures do not change.
const OVERRUN_PCT: f32 = 8.0;
/// How long the cameras as they are shown may overrun the connection.
const SMALLER_AFTER: Duration = Duration::from_secs(3);
/// How long the smallest cameras may.
const NONE_AFTER: Duration = Duration::from_secs(6);
/// After how long without any camera, and no less lost, the cameras are not the reason.
const IN_VAIN_AFTER: Duration = Duration::from_secs(10);
/// How long they are then left alone.
const LEFT_ALONE: Duration = Duration::from_secs(300);
/// How long little has to be lost without any camera before the smallest are asked for. The
/// media server needs as long to tell a single sender that the large size is not needed.
const SMALLEST_AFTER: Duration = Duration::from_secs(12);
/// How long little has to be lost with the smallest before larger ones are asked for.
const MORE_AFTER: Duration = Duration::from_secs(20);
/// The longest wait for that, after more was too much again and again.
const MORE_AFTER_AT_MOST: Duration = Duration::from_secs(300);
/// Overrun again so soon after more was asked for, that was too much.
const TOO_MUCH_WITHIN: Duration = Duration::from_secs(30);
/// A loss that stands for longer than this was reported again: voice is every five seconds, and
/// pictures more often.
const REPORTED_AGAIN_AFTER: Duration = Duration::from_secs(6);
/// How much later than the loss the media server may say that it was on somebody's own side.
const RATED_WITHIN: Duration = Duration::from_secs(10);

/// How much of the others' cameras is received at most.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum CameraLimit {
    /// As their tiles are shown.
    #[default]
    AsShown,
    /// Half the width and height they are sent in.
    Half,
    /// The smallest they are sent in.
    Smallest,
    /// Nothing.
    Off,
}

/// Looks at what is lost once a second and says what to ask for.
#[derive(Debug)]
pub(super) struct CameraRelief {
    limit: CameraLimit,
    /// How each track was at the last look.
    tracks: Vec<Heard>,
    overrun_since: Option<Duration>,
    fine_since: Option<Duration>,
    more_after: Duration,
    /// When more was asked for last.
    more_at: Option<Duration>,
    /// When less was asked for last.
    less_at: Option<Duration>,
    left_alone_until: Duration,
}

/// How a track arrives.
#[derive(Debug)]
struct Heard {
    who: ParticipantId,
    kind: TrackKind,
    bytes: u64,
    /// The loss as reported last and before that, in percent.
    lost: [f32; 2],
    /// Since when it is reported so.
    reported_at: Duration,
}

impl Heard {
    fn new(who: &ParticipantId, kind: TrackKind, now: Duration) -> Self {
        Self {
            who: who.clone(),
            kind,
            bytes: u64::MAX,
            lost: [0.0; 2],
            reported_at: now,
        }
    }

    /// Takes in the loss as it is reported now.
    const fn report(&mut self, pct: f32, now: Duration) {
        let [last, _] = self.lost;
        if pct.to_bits() != last.to_bits() {
            self.lost = [pct, last];
            self.reported_at = now;
        }
    }

    /// The loss that two reports agree on.
    fn confirmed(&self, now: Duration) -> f32 {
        let [last, before] = self.lost;
        if now.saturating_sub(self.reported_at) > REPORTED_AGAIN_AFTER {
            last
        } else {
            last.min(before)
        }
    }
}

/// What was lost since the last look.
#[derive(Debug, PartialEq)]
enum Lost {
    /// Nothing came that tells.
    Unknown,
    /// Something came, but only of people whose own connection is weak.
    OnTheirSide,
    /// In percent, of the person who lost least.
    Here(f32),
}

impl Default for CameraRelief {
    fn default() -> Self {
        Self {
            limit: CameraLimit::AsShown,
            tracks: Vec::new(),
            overrun_since: None,
            fine_since: None,
            more_after: MORE_AFTER,
            more_at: None,
            less_at: None,
            left_alone_until: Duration::ZERO,
        }
    }
}

impl CameraRelief {
    /// Takes in how `tracks` arrive at `now`, the call's clock, and returns what to receive.
    /// `others` is how many more people are in the call, and `weak` whose connection is.
    pub(super) fn follow(
        &mut self,
        tracks: &[InboundTrackStats],
        others: usize,
        weak: &WeakLinks,
        now: Duration,
    ) -> CameraLimit {
        let lost = self.least_lost(tracks, weak, now);
        let just_now = self
            .less_at
            .is_some_and(|at| now.saturating_sub(at) < RATED_WITHIN);
        if lost == Lost::OnTheirSide && just_now {
            self.less_at = None;
            self.go_to(CameraLimit::AsShown);
        } else if matches!(lost, Lost::Here(pct) if pct >= OVERRUN_PCT) {
            self.fine_since = None;
            let since = *self.overrun_since.get_or_insert(now);
            let before = self.limit;
            self.overrun(others, since, now);
            if self.limit != before {
                self.less_at = (self.limit != CameraLimit::AsShown).then_some(now);
            }
        } else {
            self.overrun_since = None;
            let since = *self.fine_since.get_or_insert(now);
            if self.limit != CameraLimit::AsShown && now.saturating_sub(since) >= self.wait() {
                self.more_at = Some(now);
                self.go_to(
                    match self.limit {
                        CameraLimit::Off => CameraLimit::Smallest,
                        CameraLimit::Smallest => CameraLimit::Half,
                        CameraLimit::Half | CameraLimit::AsShown => CameraLimit::AsShown,
                    },
                );
            }
        }
        self.limit
    }

    /// How long little has to be lost before the next step back.
    fn wait(&self) -> Duration {
        if self.limit == CameraLimit::Off {
            self.more_after
                .saturating_sub(MORE_AFTER.saturating_sub(SMALLEST_AFTER))
        } else {
            self.more_after
        }
    }

    /// The loss of the person whose tracks lost least: what the connection cannot take is
    /// missing from everybody, and a loss on one person's side from theirs alone. Only tracks
    /// that something came of since the last look count, as one that rests keeps its last loss.
    fn least_lost(&mut self, tracks: &[InboundTrackStats], weak: &WeakLinks, now: Duration) -> Lost {
        let mut before = std::mem::take(&mut self.tracks);
        let mut people: Vec<(&ParticipantId, f32)> = Vec::new();
        let mut on_their_side = false;
        for track in tracks {
            let (Some(kind), Some(bytes)) = (track.kind, track.bytes_received) else {
                continue;
            };
            let known = before
                .iter()
                .position(|heard| heard.who == track.participant && heard.kind == kind);
            let mut heard = known.map_or_else(
                || Heard::new(&track.participant, kind, now),
                |at| before.swap_remove(at),
            );
            let arrives = bytes > heard.bytes;
            heard.bytes = bytes;
            if let Some(pct) = track.packet_loss_pct {
                heard.report(pct, now);
            }
            let pct = heard.confirmed(now);
            self.tracks.push(heard);
            if !arrives || track.packet_loss_pct.is_none() {
                continue;
            }
            if weak.has(&track.participant) {
                on_their_side = true;
                continue;
            }
            match people.iter_mut().find(|(who, _)| *who == &track.participant) {
                Some((_, most)) => *most = most.max(pct),
                None => people.push((&track.participant, pct)),
            }
        }
        match people.into_iter().map(|(_, pct)| pct).reduce(f32::min) {
            Some(pct) => Lost::Here(pct),
            None if on_their_side => Lost::OnTheirSide,
            None => Lost::Unknown,
        }
    }

    fn overrun(&mut self, others: usize, since: Duration, now: Duration) {
        let lasted = now.saturating_sub(since);
        match self.limit {
            CameraLimit::AsShown | CameraLimit::Half => {
                if lasted < SMALLER_AFTER || now < self.left_alone_until {
                    return;
                }
                self.note_too_much(since);
                self.go_to(if others > 1 {
                    CameraLimit::Smallest
                } else {
                    CameraLimit::Off
                });
            }
            CameraLimit::Smallest => {
                if lasted < NONE_AFTER {
                    return;
                }
                self.note_too_much(since);
                self.go_to(CameraLimit::Off);
            }
            CameraLimit::Off => {
                if lasted < IN_VAIN_AFTER {
                    return;
                }
                self.left_alone_until = now.saturating_add(LEFT_ALONE);
                self.go_to(CameraLimit::AsShown);
            }
        }
    }

    /// Waits twice as long for more if what was asked for last was too much.
    fn note_too_much(&mut self, since: Duration) {
        let again = self
            .more_at
            .take()
            .is_some_and(|at| since.saturating_sub(at) < TOO_MUCH_WITHIN);
        self.more_after = if again {
            self.more_after.saturating_mul(2).min(MORE_AFTER_AT_MOST)
        } else {
            MORE_AFTER
        };
    }

    fn go_to(&mut self, limit: CameraLimit) {
        tracing::info!(
            from = ?self.limit,
            to = ?limit,
            more_after = ?self.more_after,
            "how much is received of the others' cameras changed"
        );
        self.limit = limit;
        self.overrun_since = None;
        self.fine_since = None;
    }
}

#[cfg(test)]
mod tests {
    use photon_platform::call_media::LinkQuality;

    use super::*;

    /// A call looked at once a second.
    #[derive(Default)]
    struct Call {
        relief: CameraRelief,
        now: Duration,
        bytes: u64,
        alone: bool,
        weak: WeakLinks,
    }

    fn track(user: &str, kind: TrackKind, bytes: u64, lost: f32) -> InboundTrackStats {
        InboundTrackStats {
            participant: ParticipantId {
                user_id: user.to_owned(),
                device_id: "D".to_owned(),
            },
            kind: Some(kind),
            bytes_received: Some(bytes),
            frames_received: 0,
            frames_decrypted: 0,
            frames_decoded: 0,
            decrypt_failures_no_key: 0,
            decrypt_failures_bad_key: 0,
            keyframe_requests_sent: 0,
            fps_shown: None,
            jitter_ms: None,
            packet_loss_pct: Some(lost),
            rtt_ms: None,
            playout_underruns: None,
        }
    }

    impl Call {
        /// For `seconds`, the voices of two people lose this much of what is sent. Returns
        /// the limits gone through, each with the second it came in.
        fn loses(&mut self, lost: [f32; 2], seconds: u64) -> Vec<(u64, CameraLimit)> {
            let mut changes = Vec::new();
            for second in 0..seconds {
                self.bytes = self.bytes.saturating_add(100);
                // No two reports of a loss are quite the same.
                let report = if self.now.as_secs() % 2 == 0 { 0.5 } else { 0.0 };
                let [a, b] = lost.map(|pct| pct + report);
                let tracks = [
                    track("a", TrackKind::Microphone, self.bytes, a),
                    track("b", TrackKind::Microphone, self.bytes, b),
                    // Turned off long ago, when much was lost.
                    track("b", TrackKind::Camera, 5, 90.0),
                    track("c", TrackKind::Microphone, 5, 0.0),
                ];
                let before = self.relief.limit;
                let others = if self.alone { 1 } else { 3 };
                let limit = self.relief.follow(&tracks, others, &self.weak, self.now);
                if limit != before {
                    changes.push((second, limit));
                }
                self.now = self.now.saturating_add(Duration::from_secs(1));
            }
            changes
        }
    }

    const FINE: [f32; 2] = [0.0, 1.0];
    const OVERRUN: [f32; 2] = [30.0, 40.0];

    #[test]
    fn an_overrun_connection_gets_smaller_cameras_then_none_and_all_back_in_steps() {
        let mut call = Call::default();
        assert_eq!(call.loses(FINE, 5), []);
        assert_eq!(
            call.loses(OVERRUN, 12),
            [(4, CameraLimit::Smallest), (11, CameraLimit::Off)]
        );
        assert_eq!(
            call.loses(FINE, 70),
            [
                (12, CameraLimit::Smallest),
                (33, CameraLimit::Half),
                (54, CameraLimit::AsShown)
            ]
        );
    }

    #[test]
    fn a_single_other_persons_camera_stops_at_once_and_comes_back_small() {
        let mut call = Call {
            alone: true,
            ..Call::default()
        };
        call.loses(FINE, 1);
        assert_eq!(call.loses(OVERRUN, 5), [(4, CameraLimit::Off)]);
        assert_eq!(call.loses(FINE, 15), [(12, CameraLimit::Smallest)]);
        assert_eq!(call.loses(OVERRUN, 8), [(7, CameraLimit::Off)]);
        assert_eq!(call.loses(FINE, 40), [(32, CameraLimit::Smallest)], "20 s more");
    }

    fn weak(users: &[&str]) -> WeakLinks {
        let links = users.iter().map(|user| {
            let who = track(user, TrackKind::Microphone, 0, 0.0).participant;
            (who, LinkQuality::Poor)
        });
        WeakLinks::new(links.collect())
    }

    #[test]
    fn what_is_lost_on_the_others_own_side_changes_nothing() {
        let mut call = Call {
            weak: weak(&["a", "b"]),
            ..Call::default()
        };
        assert_eq!(call.loses(OVERRUN, 60), []);
        call.weak = weak(&["a"]);
        assert_eq!(call.loses([30.0, 0.0], 60), [], "b loses nothing");
        assert_eq!(call.loses(OVERRUN, 5), [(4, CameraLimit::Smallest)], "b loses too");
    }

    #[test]
    fn a_camera_is_given_back_once_the_loss_turns_out_to_be_on_their_side() {
        let mut call = Call {
            alone: true,
            ..Call::default()
        };
        call.loses(FINE, 1);
        assert_eq!(call.loses(OVERRUN, 5), [(4, CameraLimit::Off)]);
        call.weak = weak(&["a", "b"]);
        assert_eq!(call.loses(OVERRUN, 60), [(0, CameraLimit::AsShown)]);
    }

    #[test]
    fn what_was_lost_while_the_connection_was_gone_changes_nothing() {
        let mut call = Call {
            alone: true,
            ..Call::default()
        };
        assert_eq!(call.loses(FINE, 5), []);
        // Every track's report after that stands for up to five seconds.
        for _ in 0..3 {
            let mut heard = Vec::new();
            for second in 0..5 {
                call.bytes = call.bytes.saturating_add(100);
                let stats = [
                    track("a", TrackKind::Microphone, call.bytes, 54.0),
                    track("a", TrackKind::Camera, call.bytes, if second == 0 { 70.0 } else { 0.0 }),
                ];
                heard.push(call.relief.follow(&stats, 1, &call.weak, call.now));
                call.now = call.now.saturating_add(Duration::from_secs(1));
            }
            assert_eq!(heard, [CameraLimit::AsShown; 5]);
            assert_eq!(call.loses(FINE, 10), []);
        }
        assert_eq!(call.loses(OVERRUN, 6), [(4, CameraLimit::Off)], "slow after all");
    }

    #[test]
    fn a_rating_long_after_the_loss_gives_nothing_back() {
        let mut call = Call::default();
        call.loses(FINE, 1);
        assert_eq!(call.loses(OVERRUN, 5), [(4, CameraLimit::Smallest)]);
        call.loses(FINE, 10);
        call.weak = weak(&["a", "b"]);
        assert_eq!(call.loses(OVERRUN, 5), []);
    }

    #[test]
    fn what_smaller_cameras_cannot_help_changes_nothing() {
        let mut call = Call::default();
        assert_eq!(call.loses([5.0, 6.0], 60), [], "ordinary loss");
        assert_eq!(call.loses([0.0, 50.0], 60), [], "one person's own connection");
        for _ in 0..10 {
            assert_eq!(call.loses(OVERRUN, 3), [], "a short dip");
            assert_eq!(call.loses(FINE, 1), []);
        }
    }

    #[test]
    fn asking_for_more_waits_longer_each_time_it_was_too_much() {
        let mut call = Call::default();
        call.loses(FINE, 1);
        call.loses(OVERRUN, 5);
        for wait in [20, 40, 80, 160, 300, 300] {
            assert_eq!(
                call.loses(FINE, wait + 2),
                [(wait, CameraLimit::Half)],
                "after {wait} s"
            );
            assert_eq!(call.loses(OVERRUN, 5), [(4, CameraLimit::Smallest)]);
        }
    }

    #[test]
    fn a_connection_that_loses_as_much_without_cameras_gets_them_back() {
        let mut call = Call::default();
        call.loses(FINE, 1);
        assert_eq!(
            call.loses(OVERRUN, 200),
            [
                (4, CameraLimit::Smallest),
                (11, CameraLimit::Off),
                (22, CameraLimit::AsShown)
            ]
        );
        assert_eq!(call.loses(OVERRUN, 150).len(), 3, "tried again after a while");
    }
}
