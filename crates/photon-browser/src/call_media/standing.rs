//! How a session's connection to its SFU stands.
//!
//! This only says what is seen, and what the SFU is told when a new signalling socket takes the
//! place of a lost one. What is done about trouble is decided in photon-core's
//! `call/recovery.rs`.
//!
//! Times are milliseconds on a clock that only goes forward.

use std::time::Duration;

use livekit_protocol::signal_request::Message;
use livekit_protocol::{SyncState, UpdateSubscription};
use photon_platform::call_media::{CallState, CallStats, ResumeState, Resuming, SfuSilence};

use super::{Room, Target};

/// For how long nothing has come on a media connection when the browser calls it disconnected.
const NOTICED_AFTER: Duration = Duration::from_secs(5);

#[derive(Debug)]
pub struct Standing {
    /// The SFU ended the session, or this client did.
    over: bool,
    /// The socket is closed and none has taken its place yet.
    cut_off: bool,
    /// The device is on another network than the connections were made on.
    moved: bool,
    /// Requests made while there was no socket.
    unsent: Vec<Message>,
    /// Since when the SFU owes an answer on the socket.
    asked_ms: Option<f64>,
    publisher_lost_ms: Option<f64>,
    subscriber_lost_ms: Option<f64>,
    resuming: Resuming,
}

impl Default for Standing {
    fn default() -> Self {
        Self {
            over: false,
            cut_off: false,
            moved: false,
            unsent: Vec::new(),
            asked_ms: None,
            publisher_lost_ms: None,
            subscriber_lost_ms: None,
            resuming: Resuming {
                state: ResumeState::Ready,
                done: 0,
            },
        }
    }
}

impl Standing {
    pub const fn end(&mut self) {
        self.over = true;
    }

    #[must_use]
    pub const fn is_over(&self) -> bool {
        self.over
    }

    /// The socket closed.
    pub const fn cut_off(&mut self) {
        self.cut_off = true;
    }

    /// The device came onto a network. The connections may look alive and carry nothing any more.
    pub const fn moved(&mut self) {
        self.moved = true;
    }

    #[must_use]
    pub const fn is_cut_off(&self) -> bool {
        self.cut_off
    }

    /// Keep `message` for the next socket when there is none now; otherwise it is given back to
    /// be sent.
    pub fn hold_back(&mut self, message: Message) -> Option<Message> {
        if !self.cut_off {
            return Some(message);
        }
        if still_counts(&message) {
            self.unsent.push(message);
        }
        None
    }

    /// The SFU was asked something at `now_ms`. An earlier question it has not answered keeps
    /// counting.
    pub fn asked(&mut self, now_ms: f64) {
        self.asked_ms.get_or_insert(now_ms);
    }

    /// Something came on the socket, whatever it was.
    pub const fn heard(&mut self) {
        self.asked_ms = None;
    }

    const fn lost(&mut self, connection: Target) -> &mut Option<f64> {
        match connection {
            Target::Publisher => &mut self.publisher_lost_ms,
            Target::Subscriber => &mut self.subscriber_lost_ms,
        }
    }

    /// The browser calls `connection` disconnected or failed.
    pub fn media_lost(&mut self, connection: Target, now_ms: f64) {
        self.lost(connection).get_or_insert(now_ms);
    }

    pub const fn media_back(&mut self, connection: Target) {
        *self.lost(connection) = None;
    }

    #[must_use]
    pub fn is_trying(&self) -> bool {
        self.resuming.state == ResumeState::Running
    }

    pub const fn try_started(&mut self) {
        self.resuming.state = ResumeState::Running;
    }

    /// The SFU did not answer; it can be asked again.
    pub const fn not_reached(&mut self) {
        self.resuming.state = ResumeState::Ready;
    }

    /// Only a new session helps.
    pub const fn refused(&mut self) {
        self.resuming.state = ResumeState::Refused;
    }

    /// A new socket takes over. What to tell the SFU first on it, as what was sent just before
    /// the old one was lost may not have arrived. `None` when the session cannot go on: whether
    /// the SFU heard of a track it has not confirmed is not known.
    pub fn taken_over(&mut self, room: &Room) -> Option<Vec<Message>> {
        let mut unsent = std::mem::take(&mut self.unsent);
        // Nobody waits any more for a track that was given up meanwhile.
        unsent.retain(|request| match request {
            Message::AddTrack(track) => room.awaits(&track.cid),
            _ => true,
        });
        let asked_for = |cid: &str| {
            unsent
                .iter()
                .any(|request| matches!(request, Message::AddTrack(track) if track.cid == cid))
        };
        if !room.unconfirmed().all(asked_for) {
            self.refused();
            return None;
        }
        self.cut_off = false;
        self.moved = false;
        self.asked_ms = None;
        self.resuming = Resuming {
            state: ResumeState::Ready,
            done: self.resuming.done.saturating_add(1),
        };
        let mut first = vec![Message::SyncState(SyncState {
            // Every track is wanted, as the room was joined with `auto_subscribe`.
            subscription: Some(UpdateSubscription::default()),
            publish_tracks: room.publications(),
            ..SyncState::default()
        })];
        first.append(&mut unsent);
        Some(first)
    }

    /// The counters of the connection at `now_ms`.
    #[must_use]
    pub fn call_stats(&self, now_ms: f64) -> CallStats {
        let since = |then: f64| Duration::try_from_secs_f64((now_ms - then) / 1000.0).unwrap_or_default();
        let lost = [self.publisher_lost_ms, self.subscriber_lost_ms];
        CallStats {
            state: if self.over {
                CallState::Ended
            } else if self.cut_off || self.moved {
                CallState::Reconnecting
            } else {
                CallState::Connected
            },
            silence: SfuSilence {
                media: lost
                    .into_iter()
                    .flatten()
                    .map(|then| since(then).saturating_add(NOTICED_AFTER))
                    .max()
                    .unwrap_or_default(),
                signalling: self.asked_ms.map_or_default(since),
            },
            resuming: self.resuming,
            ..CallStats::default()
        }
    }
}

/// Whether a request that did not leave is still to be sent. Negotiation and pings belong to the
/// socket they were meant for.
const fn still_counts(request: &Message) -> bool {
    !matches!(
        request,
        Message::Offer(_)
            | Message::Answer(_)
            | Message::Trickle(_)
            | Message::Ping(_)
            | Message::PingReq(_)
    )
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic)]
mod tests {
    use livekit_protocol::{AddTrackRequest, SessionDescription};
    use photon_platform::call_media::TrackKind;

    use super::*;

    fn add_track(cid: &str) -> Message {
        Message::AddTrack(AddTrackRequest {
            cid: cid.to_owned(),
            ..AddTrackRequest::default()
        })
    }

    #[test]
    fn a_closed_socket_is_told_apart_from_lost_media_and_from_the_end() {
        let mut standing = Standing::default();
        let call = standing.call_stats(1_000.0);
        assert_eq!(call.state, CallState::Connected);
        assert_eq!(call.silence, SfuSilence::default());
        assert_eq!(call.resuming.state, ResumeState::Ready);

        standing.media_lost(Target::Subscriber, 1_000.0);
        assert_eq!(standing.call_stats(1_000.0).state, CallState::Connected);
        standing.cut_off();
        assert_eq!(standing.call_stats(1_000.0).state, CallState::Reconnecting);
        standing.end();
        assert_eq!(standing.call_stats(1_000.0).state, CallState::Ended);
    }

    #[test]
    fn another_network_needs_a_resume_and_does_not_hold_requests_back() {
        let mut standing = Standing::default();
        standing.moved();
        assert_eq!(standing.call_stats(0.0).state, CallState::Reconnecting);
        assert!(!standing.is_cut_off());
        assert!(standing.hold_back(Message::Ping(1)).is_some());
        standing.taken_over(&Room::default());
        assert_eq!(standing.call_stats(0.0).state, CallState::Connected);
    }

    #[test]
    fn media_is_silent_from_before_the_browser_noticed_until_both_connections_are_back() {
        let mut standing = Standing::default();
        standing.media_lost(Target::Subscriber, 1_000.0);
        // Disconnected, then failed: one silence.
        standing.media_lost(Target::Subscriber, 9_000.0);
        standing.media_lost(Target::Publisher, 3_000.0);
        let media = |standing: &Standing| standing.call_stats(11_000.0).silence.media;
        assert_eq!(media(&standing), Duration::from_secs(15));
        standing.media_back(Target::Subscriber);
        assert_eq!(media(&standing), Duration::from_secs(13));
        standing.media_back(Target::Publisher);
        assert_eq!(media(&standing), Duration::ZERO);
    }

    #[test]
    fn signalling_is_silent_from_the_first_question_left_open() {
        let mut standing = Standing::default();
        standing.asked(1_000.0);
        standing.asked(6_000.0);
        let signalling = |standing: &Standing| standing.call_stats(8_000.0).silence.signalling;
        assert_eq!(signalling(&standing), Duration::from_secs(7));
        standing.heard();
        assert_eq!(signalling(&standing), Duration::ZERO);
    }

    #[test]
    fn requests_wait_for_a_socket_unless_they_belong_to_the_lost_one() {
        let mut room = Room::default();
        let mut standing = Standing::default();
        assert!(standing.hold_back(add_track("early")).is_some());

        standing.cut_off();
        standing.try_started();
        room.announce(TrackKind::Camera, "wanted");
        for message in [
            add_track("wanted"),
            add_track("given up"),
            Message::Offer(SessionDescription::default()),
            Message::Ping(1),
        ] {
            assert!(standing.hold_back(message).is_none());
        }

        let told = standing.taken_over(&room).expect("it can go on");
        let [Message::SyncState(_), kept] = told.as_slice() else {
            panic!("told {told:?}");
        };
        assert_eq!(*kept, add_track("wanted"));
        let call = standing.call_stats(0.0);
        assert_eq!(call.state, CallState::Connected);
        assert_eq!((call.resuming.state, call.resuming.done), (ResumeState::Ready, 1));
        assert!(standing.hold_back(Message::Ping(2)).is_some());
    }

    #[test]
    fn the_sfu_is_told_of_the_tracks_it_confirmed() {
        let mut room = Room::default();
        room.announce(TrackKind::Microphone, "cid");
        room.track_published("cid", "TR_mic");
        let told = Standing::default().taken_over(&room).expect("it can go on");
        let [Message::SyncState(sync)] = told.as_slice() else {
            panic!("told {told:?}");
        };
        let [published] = sync.publish_tracks.as_slice() else {
            panic!("published {:?}", sync.publish_tracks);
        };
        assert_eq!(published.cid, "cid");
        let sid = published.track.as_ref().map(|track| track.sid.as_str());
        assert_eq!(sid, Some("TR_mic"));
    }

    #[test]
    fn a_track_the_sfu_may_not_have_heard_of_needs_a_new_session() {
        let mut room = Room::default();
        room.announce(TrackKind::Microphone, "cid");
        let mut standing = Standing::default();
        standing.cut_off();
        assert_eq!(standing.taken_over(&room), None);
        assert_eq!(standing.call_stats(0.0).resuming.state, ResumeState::Refused);
    }

    #[test]
    fn an_sfu_that_was_not_reached_can_be_asked_again() {
        let mut standing = Standing::default();
        standing.try_started();
        assert_eq!(standing.call_stats(0.0).resuming.state, ResumeState::Running);
        standing.not_reached();
        let resuming = standing.call_stats(0.0).resuming;
        assert_eq!((resuming.state, resuming.done), (ResumeState::Ready, 0));
    }
}
