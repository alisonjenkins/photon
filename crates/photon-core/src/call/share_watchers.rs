//! Who watches whose screen share: tells the people whose shares this device watches, and
//! keeps who watches this device's own.
//!
//! The word goes as an Olm-encrypted message straight to the device that shares
//! ([`photon_matrixrtc::share_watch`]), so neither the room nor the homeserver learns who
//! watches. It is sent beside the call's own loop: a slow homeserver must not hold up a call
//! control for a courtesy.

use std::collections::BTreeSet;
use std::sync::Arc;

use photon_matrixrtc::share_watch;
use photon_matrixrtc::to_device::{ReceivedToDevice, ToDeviceMessage, ToDevicePort};
use photon_platform::call_media::ParticipantId;
use futures_channel::mpsc::UnboundedReceiver;
use futures_util::StreamExt as _;

use super::keys::{KeyClock, Timed};

/// How often one message is tried before it is given up.
const ATTEMPTS: u32 = 3;
/// The wait after a failed try.
const RETRY_AFTER_MS: u64 = 2_000;

/// A device in the call, as an ordered key.
type Device = (String, String);

fn device(participant: &ParticipantId) -> Device {
    (participant.user_id.clone(), participant.device_id.clone())
}

/// The devices this one has told that it watches their share.
#[derive(Debug, Default)]
pub struct ToldSharers(BTreeSet<Device>);

impl ToldSharers {
    /// The messages that bring the sharers up to date, now that this device watches the
    /// shares of `watched` and `in_call` are the devices in the call. A device that left is
    /// told nothing.
    pub fn update(
        &mut self,
        room_id: &str,
        watched: &[ParticipantId],
        in_call: &[ParticipantId],
    ) -> Vec<ToDeviceMessage> {
        if self.0.is_empty() && watched.is_empty() {
            return Vec::new();
        }
        let present: BTreeSet<Device> = in_call.iter().map(device).collect();
        let now: BTreeSet<Device> = watched
            .iter()
            .map(device)
            .filter(|sharer| present.contains(sharer))
            .collect();
        let stopped = self.0.difference(&now).filter(|sharer| present.contains(*sharer));
        let started = now.difference(&self.0);
        let messages = stopped
            .map(|sharer| message(room_id, sharer, false))
            .chain(started.map(|sharer| message(room_id, sharer, true)))
            .collect();
        self.0 = now;
        messages
    }
}

fn message(room_id: &str, (user_id, device_id): &Device, watching: bool) -> ToDeviceMessage {
    ToDeviceMessage {
        event_type: share_watch::event_type(),
        user_id: user_id.clone(),
        device_id: device_id.clone(),
        content: share_watch::content(room_id, watching),
    }
}

/// The devices that watch this device's own share, by their own word.
#[derive(Debug, Default)]
pub struct ShareWatchers(BTreeSet<Device>);

impl ShareWatchers {
    /// Takes in a message from a device in the call; `true` when it changed who watches. One
    /// from anybody else, or a malformed one, is dropped.
    pub fn heard(&mut self, event: &ReceivedToDevice, in_call: &[ParticipantId]) -> bool {
        let known = in_call.iter().any(|participant| {
            participant.user_id == event.user_id && participant.device_id == event.device_id
        });
        let watching = share_watch::is_watching(&event.content).filter(|_| known);
        let Some(watching) = watching else {
            tracing::warn!(known, "dropped a message about who watches the share");
            return false;
        };
        let sender = (event.user_id.clone(), event.device_id.clone());
        if watching {
            self.0.insert(sender)
        } else {
            self.0.remove(&sender)
        }
    }

    /// Drops the devices that are not in `in_call`; `true` when any was.
    pub fn retain_present(&mut self, in_call: &[ParticipantId]) -> bool {
        let before = self.0.len();
        let present: BTreeSet<Device> = in_call.iter().map(device).collect();
        self.0.retain(|watcher| present.contains(watcher));
        self.0.len() != before
    }

    /// Forgets everybody: the share is over, and the next one starts with nobody.
    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// The people who watch, by user id, sorted, each once.
    #[must_use]
    pub fn users(&self) -> Vec<String> {
        let mut users: Vec<String> = self.0.iter().map(|(user, _)| user.clone()).collect();
        users.dedup();
        users
    }
}

/// Sends each of `messages` in turn, trying a failed one again a few times, until the call
/// that queues them is over.
pub(super) async fn send_all<T: ToDevicePort>(
    port: Arc<T>,
    clock: Arc<dyn KeyClock>,
    mut messages: UnboundedReceiver<ToDeviceMessage>,
) {
    let port = Timed::new(&*port, &*clock);
    while let Some(message) = messages.next().await {
        for attempt in 1..=ATTEMPTS {
            match port.send(message.clone()).await {
                Ok(()) => break,
                Err(error) => {
                    tracing::warn!(attempt, %error, "telling a sharer who watches failed");
                }
            }
            if attempt < ATTEMPTS {
                clock.sleep(RETRY_AFTER_MS).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: &str = "!call:example.org";

    fn who(user: &str, device: &str) -> ParticipantId {
        ParticipantId {
            user_id: user.to_owned(),
            device_id: device.to_owned(),
        }
    }

    fn told(messages: &[ToDeviceMessage]) -> Vec<(&str, Option<bool>)> {
        messages
            .iter()
            .map(|message| {
                (
                    message.device_id.as_str(),
                    share_watch::is_watching(&message.content),
                )
            })
            .collect()
    }

    fn says(from: &ParticipantId, watching: bool) -> ReceivedToDevice {
        ReceivedToDevice {
            event_type: share_watch::event_type(),
            user_id: from.user_id.clone(),
            device_id: from.device_id.clone(),
            content: share_watch::content(ROOM, watching),
        }
    }

    #[test]
    fn a_sharer_is_told_once_when_watching_starts_and_once_when_it_stops() {
        let (bob, amy) = (who("@bob:x", "B"), who("@amy:x", "A"));
        let call = [bob.clone(), amy];
        let mut sharers = ToldSharers::default();
        assert!(sharers.update(ROOM, &[], &call).is_empty());
        let watched = [bob];
        assert_eq!(told(&sharers.update(ROOM, &watched, &call)), [("B", Some(true))]);
        assert!(sharers.update(ROOM, &watched, &call).is_empty());
        assert_eq!(told(&sharers.update(ROOM, &[], &call)), [("B", Some(false))]);
        assert!(sharers.update(ROOM, &[], &call).is_empty());
    }

    #[test]
    fn a_sharer_who_left_is_told_nothing_and_told_anew_once_back() {
        let bob = [who("@bob:x", "B")];
        let mut sharers = ToldSharers::default();
        assert!(sharers.update(ROOM, &bob, &[]).is_empty());
        assert_eq!(sharers.update(ROOM, &bob, &bob).len(), 1);
        assert!(sharers.update(ROOM, &bob, &[]).is_empty());
        assert_eq!(told(&sharers.update(ROOM, &bob, &bob)), [("B", Some(true))]);
    }

    #[test]
    fn a_person_watching_on_two_devices_is_listed_once_until_both_stop() {
        let (phone, desk) = (who("@bob:x", "PHONE"), who("@bob:x", "DESK"));
        let call = [phone.clone(), desk.clone()];
        let mut watchers = ShareWatchers::default();
        assert!(watchers.heard(&says(&phone, true), &call));
        assert!(!watchers.heard(&says(&phone, true), &call), "already known");
        assert!(watchers.heard(&says(&desk, true), &call));
        assert_eq!(watchers.users(), ["@bob:x"]);
        assert!(watchers.heard(&says(&phone, false), &call));
        assert_eq!(watchers.users(), ["@bob:x"]);
        assert!(watchers.retain_present(&[phone]));
        assert!(watchers.users().is_empty());
    }

    #[test]
    fn a_stranger_and_a_malformed_message_are_dropped() {
        let bob = who("@bob:x", "B");
        let mut watchers = ShareWatchers::default();
        assert!(!watchers.heard(&says(&bob, true), &[who("@bob:x", "OTHER")]));
        let mut malformed = says(&bob, true);
        malformed.content = serde_json::Value::Null;
        assert!(!watchers.heard(&malformed, &[bob]));
        assert!(watchers.users().is_empty());
    }
}
