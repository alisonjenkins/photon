//! Whose connection to the call is poor or lost, so each tile can say so.
//!
//! The media server rates every connection, this device's own included
//! ([`MediaSession::weak_links`]). One that is fine is not listed.
//!
//! [`MediaSession::weak_links`]: photon_platform::call_media::MediaSession::weak_links

use photon_matrixrtc::sfu_grant::SfuGrantProvider;
use photon_platform::call_media::{CallMediaBackend, LinkQuality, ParticipantId};

use super::session::{CallSession, MembershipPort};

/// The devices in the held call with a poor or lost connection.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct WeakLinks(Vec<(ParticipantId, LinkQuality)>);

impl WeakLinks {
    /// Sorted, so two reports of the same devices compare equal.
    #[must_use]
    pub fn new(mut links: Vec<(ParticipantId, LinkQuality)>) -> Self {
        links.retain(|(_, quality)| *quality != LinkQuality::Fine);
        links.sort_by(|(a, _), (b, _)| (&a.user_id, &a.device_id).cmp(&(&b.user_id, &b.device_id)));
        Self(links)
    }

    /// How `user_id`'s connection is: the worst of their devices', as a person has one tile.
    #[must_use]
    pub fn of_user(&self, user_id: &str) -> LinkQuality {
        self.0
            .iter()
            .filter(|(device, _)| device.user_id == user_id)
            .map(|(_, quality)| *quality)
            .max()
            .unwrap_or_default()
    }

    /// Whether the connection of `device` is poor or lost.
    pub(super) fn has(&self, device: &ParticipantId) -> bool {
        self.0.iter().any(|(weak, _)| weak == device)
    }

    /// Reads the media again and says whether anyone's connection changed.
    pub(super) fn follow<M, G, S>(&mut self, session: &CallSession<M, G, S>) -> bool
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
    {
        let now = Self::new(session.weak_links());
        if now == *self {
            return false;
        }
        tracing::debug!(links = ?now.0, "the call's weak connections changed");
        *self = now;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(user: &str, device: &str) -> ParticipantId {
        ParticipantId {
            user_id: user.to_owned(),
            device_id: device.to_owned(),
        }
    }

    #[test]
    fn a_person_is_as_weak_as_their_worst_device() {
        let links = WeakLinks::new(vec![
            (id("@a:x.test", "A2"), LinkQuality::Lost),
            (id("@a:x.test", "A1"), LinkQuality::Poor),
            (id("@b:x.test", "B1"), LinkQuality::Poor),
        ]);
        assert_eq!(links.of_user("@a:x.test"), LinkQuality::Lost);
        assert_eq!(links.of_user("@b:x.test"), LinkQuality::Poor);
        assert_eq!(links.of_user("@c:x.test"), LinkQuality::Fine);
    }

    #[test]
    fn two_reports_of_the_same_devices_are_equal_in_any_order() {
        let (a, b) = (id("@a:x.test", "A1"), id("@b:x.test", "B1"));
        let one = WeakLinks::new(vec![
            (a.clone(), LinkQuality::Poor),
            (b.clone(), LinkQuality::Lost),
        ]);
        let two = WeakLinks::new(vec![
            (b, LinkQuality::Lost),
            (id("@c:x.test", "C1"), LinkQuality::Fine),
            (a, LinkQuality::Poor),
        ]);
        assert_eq!(one, two);
    }
}
