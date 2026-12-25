//! Watching a video of the chat together (spec 021 B23): what is shown, who last changed it,
//! and whether this device watches.
//!
//! Anybody in the call may show a video, and anybody who watches may play, pause or move
//! through it. The change with the highest turn is how it stands for everyone. Whoever made it
//! tells those who come later.

use std::time::Duration;

use photon_matrixrtc::to_device::{ReceivedToDevice, ToDeviceMessage};
pub use photon_matrixrtc::watch_word::Showing;
use photon_matrixrtc::watch_word::Host;
use photon_matrixrtc::watch_word::WatchWord;
use photon_platform::call_media::ParticipantId;

/// What the user wants.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchRequest {
    /// Show this video, or play, pause or move through the one shown.
    Show(Showing),
    /// Watch what somebody shows.
    Join,
    /// Watch no longer. For whoever showed the video, it is over for everybody.
    Leave,
}

/// A video that is shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchStatus {
    pub showing: Showing,
    /// Goes up with each change.
    pub turn: u64,
    /// Who showed it, by user id.
    pub host: String,
    /// This device showed it.
    pub hosting: bool,
    pub joined: bool,
}

#[derive(Debug, Clone)]
struct Shown {
    showing: Showing,
    since: Duration,
    turn: u64,
    /// Who made the last change; this device for `None`.
    by: Option<ParticipantId>,
    /// Who showed the video first; this device for `None`.
    host: Option<ParticipantId>,
    joined: bool,
}

/// What is shown in one call.
#[derive(Debug)]
pub struct WatchTogether {
    room_id: String,
    own: ParticipantId,
    shown: Option<Shown>,
    /// The last turn heard of or taken, kept when the watching is over.
    turn: u64,
    /// The devices that were in the call when last looked.
    known: Vec<ParticipantId>,
}

impl WatchTogether {
    #[must_use]
    pub const fn new(room_id: String, own: ParticipantId) -> Self {
        Self {
            room_id,
            own,
            shown: None,
            turn: 0,
            known: Vec::new(),
        }
    }

    /// What is shown now, if anything is.
    #[must_use]
    pub fn status(&self) -> Option<WatchStatus> {
        let shown = self.shown.as_ref()?;
        Some(WatchStatus {
            showing: shown.showing.clone(),
            turn: shown.turn,
            host: shown.host.as_ref().unwrap_or(&self.own).user_id.clone(),
            hosting: shown.host.is_none(),
            joined: shown.joined,
        })
    }

    /// Does what the user `wants` at `now`, and gives what to tell the others `in_call`.
    pub fn apply(
        &mut self,
        wants: WatchRequest,
        in_call: &[ParticipantId],
        now: Duration,
    ) -> Vec<ToDeviceMessage> {
        match wants {
            WatchRequest::Show(showing) => {
                self.turn = self.turn.saturating_add(1);
                let host = self
                    .shown
                    .take()
                    .filter(|shown| shown.showing.event_id == showing.event_id)
                    .and_then(|shown| shown.host);
                self.shown = Some(Shown {
                    showing,
                    since: now,
                    turn: self.turn,
                    by: None,
                    host,
                    joined: true,
                });
                self.tell(in_call, now)
            }
            WatchRequest::Join => {
                if let Some(shown) = &mut self.shown {
                    shown.joined = true;
                }
                Vec::new()
            }
            WatchRequest::Leave => {
                let hosts = self.shown.as_ref().is_some_and(|shown| shown.host.is_none());
                if !hosts {
                    if let Some(shown) = &mut self.shown {
                        shown.joined = false;
                    }
                    return Vec::new();
                }
                self.shown = None;
                self.turn = self.turn.saturating_add(1);
                self.tell(in_call, now)
            }
        }
    }

    /// Takes in a message at `now`; `true` when it changed what is shown. A malformed or late
    /// one, and one of a device that is not in the call, are dropped.
    pub fn heard(
        &mut self,
        event: &ReceivedToDevice,
        in_call: &[ParticipantId],
        now: Duration,
    ) -> bool {
        let from = in_call.iter().find(|participant| {
            participant.user_id == event.user_id && participant.device_id == event.device_id
        });
        let word = WatchWord::read(&event.content, &self.room_id);
        let (Some(from), Some(word)) = (from, word) else {
            tracing::warn!(known = from.is_some(), "dropped a word on watching together");
            return false;
        };
        // Two changes at once have the same turn. Everybody goes by the same one of them.
        let by = self
            .shown
            .as_ref()
            .map(|shown| shown.by.as_ref().unwrap_or(&self.own));
        let newer = word.turn > self.turn
            || (word.turn == self.turn && by.is_some_and(|by| order(from) > order(by)));
        if !newer {
            return false;
        }
        self.turn = word.turn;
        let before = self.shown.take();
        let Some(showing) = word.showing else {
            return before.is_some();
        };
        let before = before.filter(|before| before.showing.event_id == showing.event_id);
        // One who comes later hears of it from others than its host. A host who is not in the
        // call says nothing.
        let host = word.host.as_ref().and_then(|host| {
            in_call.iter().find(|participant| {
                participant.user_id == host.user_id && participant.device_id == host.device_id
            })
        });
        let (host, joined) = before.map_or_else(
            || (Some(host.unwrap_or(from).clone()), false),
            |before| (before.host, before.joined),
        );
        self.shown = Some(Shown {
            showing,
            since: now,
            turn: word.turn,
            by: Some(from.clone()),
            host,
            joined,
        });
        true
    }

    /// Looks at who is `in_call` at `now`: gives what to tell those who are new, and whether
    /// what is shown changed. What nobody here watches goes with the one who showed it.
    pub fn look(
        &mut self,
        in_call: &[ParticipantId],
        now: Duration,
    ) -> (Vec<ToDeviceMessage>, bool) {
        let new: Vec<_> = in_call
            .iter()
            .filter(|participant| !self.known.contains(participant))
            .cloned()
            .collect();
        self.known = in_call.to_vec();
        let gone = self.shown.take_if(|shown| {
            let host = shown.host.as_ref();
            !shown.joined && host.is_some_and(|host| !in_call.contains(host))
        });
        // Its host tells them too: whoever changed it last may have left.
        let ours = self
            .shown
            .as_ref()
            .is_some_and(|shown| shown.by.is_none() || shown.host.is_none());
        let words = if ours && !new.is_empty() {
            self.tell(&new, now)
        } else {
            Vec::new()
        };
        (words, gone.is_some())
    }

    /// How it stands at `now`, for each of `devices`.
    fn tell(&self, devices: &[ParticipantId], now: Duration) -> Vec<ToDeviceMessage> {
        let showing = self.shown.as_ref().map(|shown| Showing {
            at: position(&shown.showing, shown.since, now),
            ..shown.showing.clone()
        });
        let host = self.shown.as_ref().map(|shown| {
            let host = shown.host.as_ref().unwrap_or(&self.own);
            Host {
                user_id: host.user_id.clone(),
                device_id: host.device_id.clone(),
            }
        });
        let word = WatchWord {
            turn: self.turn,
            showing,
            host,
        };
        let content = word.content(&self.room_id);
        devices
            .iter()
            .map(|device| ToDeviceMessage {
                event_type: WatchWord::event_type(),
                user_id: device.user_id.clone(),
                device_id: device.device_id.clone(),
                content: content.clone(),
            })
            .collect()
    }
}

/// How far into the video everybody is at `now`, who were at [`Showing::at`] at `since`.
#[must_use]
pub const fn position(showing: &Showing, since: Duration, now: Duration) -> Duration {
    if showing.playing {
        showing.at.saturating_add(now.saturating_sub(since))
    } else {
        showing.at
    }
}

fn order(device: &ParticipantId) -> (&str, &str) {
    (&device.user_id, &device.device_id)
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "a failed expectation fails the test")]
mod tests {
    use super::*;

    const ROOM: &str = "!call:example.org";

    const fn at(secs: u64) -> Duration {
        Duration::from_secs(secs)
    }

    fn who(user: &str) -> ParticipantId {
        ParticipantId {
            user_id: format!("@{user}:x"),
            device_id: user.to_uppercase(),
        }
    }

    fn video(id: &str, playing: bool, secs: u64) -> Showing {
        Showing {
            event_id: id.to_owned(),
            playing,
            at: at(secs),
        }
    }

    /// One device of a call, and what it is told.
    struct Side {
        me: ParticipantId,
        others: Vec<ParticipantId>,
        together: WatchTogether,
    }

    impl Side {
        fn new(me: &str, others: &[&str]) -> Self {
            let me = who(me);
            Self {
                together: WatchTogether::new(ROOM.to_owned(), me.clone()),
                me,
                others: others.iter().map(|other| who(other)).collect(),
            }
        }

        fn wants(&mut self, wants: WatchRequest, now: u64) -> Vec<ToDeviceMessage> {
            self.together.apply(wants, &self.others, at(now))
        }

        /// Hears what of `words`, sent by `from`, is for this device.
        fn hears(&mut self, from: &Self, words: &[ToDeviceMessage], now: u64) -> bool {
            let mine = words
                .iter()
                .find(|word| word.device_id == self.me.device_id)
                .expect("a word for this device");
            let event = ReceivedToDevice {
                event_type: mine.event_type.clone(),
                user_id: from.me.user_id.clone(),
                device_id: from.me.device_id.clone(),
                content: mine.content.clone(),
            };
            self.together.heard(&event, &self.others, at(now))
        }

        fn shown(&self) -> WatchStatus {
            self.together.status().expect("something is shown")
        }
    }

    fn amy_shows_bob() -> (Side, Side) {
        let (mut amy, mut bob) = (Side::new("amy", &["bob"]), Side::new("bob", &["amy"]));
        let words = amy.wants(WatchRequest::Show(video("$one", true, 0)), 10);
        assert!(bob.hears(&amy, &words, 20));
        (amy, bob)
    }

    #[test]
    fn a_shown_video_waits_for_the_others_to_join() {
        let (amy, mut bob) = amy_shows_bob();
        assert!(amy.shown().joined && amy.shown().hosting);
        let shown = bob.shown();
        assert!(!shown.joined && !shown.hosting);
        assert_eq!(shown.host, "@amy:x");
        assert!(bob.wants(WatchRequest::Join, 21).is_empty(), "nobody needs to know");
        assert!(bob.shown().joined);
    }

    #[test]
    fn whoever_watches_can_change_how_it_plays_for_all() {
        let (mut amy, mut bob) = amy_shows_bob();
        bob.wants(WatchRequest::Join, 21);
        let words = bob.wants(WatchRequest::Show(video("$one", false, 7)), 22);
        assert!(amy.hears(&bob, &words, 13));
        let shown = amy.shown();
        assert_eq!(shown.showing, video("$one", false, 7));
        assert!(shown.joined && shown.hosting);
        assert_eq!(shown.host, "@amy:x", "she still showed it");
        assert_eq!(bob.shown().host, "@amy:x");
    }

    #[test]
    fn of_two_changes_at_once_everybody_takes_the_same() {
        let (mut amy, mut bob) = amy_shows_bob();
        bob.wants(WatchRequest::Join, 21);
        let hers = amy.wants(WatchRequest::Show(video("$one", true, 30)), 12);
        let his = bob.wants(WatchRequest::Show(video("$one", false, 5)), 22);
        amy.hears(&bob, &his, 13);
        bob.hears(&amy, &hers, 23);
        assert_eq!(amy.shown().showing, bob.shown().showing);
    }

    #[test]
    fn it_is_over_for_all_when_its_host_stops_and_for_one_when_another_does() {
        let (mut amy, mut bob) = amy_shows_bob();
        bob.wants(WatchRequest::Join, 21);
        assert!(bob.wants(WatchRequest::Leave, 22).is_empty());
        assert!(!bob.shown().joined && amy.shown().joined);
        let words = amy.wants(WatchRequest::Leave, 13);
        assert_eq!(amy.together.status(), None);
        assert!(bob.hears(&amy, &words, 23));
        assert_eq!(bob.together.status(), None);
    }

    #[test]
    fn another_video_has_to_be_joined_anew() {
        let (mut amy, mut bob) = amy_shows_bob();
        bob.wants(WatchRequest::Join, 21);
        let words = amy.wants(WatchRequest::Show(video("$two", true, 0)), 14);
        assert!(bob.hears(&amy, &words, 24));
        assert!(!bob.shown().joined);
        assert_eq!(bob.shown().showing.event_id, "$two");
    }

    #[test]
    fn a_late_word_and_a_stranger_change_nothing() {
        let (mut amy, mut bob) = amy_shows_bob();
        let first = amy.wants(WatchRequest::Show(video("$one", true, 1)), 11);
        let second = amy.wants(WatchRequest::Show(video("$one", false, 2)), 12);
        assert!(bob.hears(&amy, &second, 22));
        assert!(!bob.hears(&amy, &first, 23));
        assert_eq!(bob.shown().showing, video("$one", false, 2));
        let third = amy.wants(WatchRequest::Leave, 13);
        bob.others.clear();
        assert!(!bob.hears(&amy, &third, 24));
    }

    #[test]
    fn those_who_come_later_are_told_how_far_it_is() {
        let (mut amy, _) = amy_shows_bob();
        let mut cat = Side::new("cat", &["amy", "bob"]);
        let bob = amy.others.clone();
        amy.together.look(&bob, at(10));
        assert!(amy.together.look(&bob, at(11)).0.is_empty(), "he knows");
        amy.others.push(who("cat"));
        let (words, _) = amy.together.look(&amy.others.clone(), at(15));
        assert_eq!(words.len(), 1);
        assert!(cat.hears(&amy, &words, 50));
        assert_eq!(cat.shown().showing, video("$one", true, 5));
        assert_eq!(position(&cat.shown().showing, at(50), at(53)), at(8));
    }

    #[test]
    fn those_who_come_later_know_who_shows_it() {
        let (mut amy, mut bob) = amy_shows_bob();
        bob.together.look(&bob.others.clone(), at(20));
        bob.wants(WatchRequest::Join, 21);
        let words = bob.wants(WatchRequest::Show(video("$one", true, 25)), 22);
        assert!(amy.hears(&bob, &words, 13));
        amy.together.look(&amy.others.clone(), at(13));
        for (teller, others) in [(&mut bob, ["amy", "cat"]), (&mut amy, ["bob", "cat"])] {
            let mut cat = Side::new("cat", &["amy", "bob"]);
            let (words, _) = teller.together.look(&others.map(who), at(30));
            assert!(cat.hears(teller, &words, 50), "either of them tells");
            assert_eq!(cat.shown().host, "@amy:x");
            assert!(!cat.shown().hosting);
        }
        let mut cat = Side::new("cat", &["bob"]);
        bob.together.known.clear();
        let (words, _) = bob.together.look(&["cat"].map(who), at(31));
        assert!(cat.hears(&bob, &words, 51));
        assert_eq!(cat.shown().host, "@bob:x", "amy left");
    }

    #[test]
    fn an_offer_goes_with_its_host_and_a_video_somebody_watches_stays() {
        let (_, mut bob) = amy_shows_bob();
        assert!(!bob.together.look(&[who("amy")], at(21)).1);
        let mut watching = Side::new("bob", &["amy"]);
        watching.together.shown.clone_from(&bob.together.shown);
        watching.wants(WatchRequest::Join, 21);
        assert!(bob.together.look(&[], at(22)).1);
        assert_eq!(bob.together.status(), None);
        assert!(!watching.together.look(&[], at(22)).1);
        assert!(watching.shown().joined);
    }
}
