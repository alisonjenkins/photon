//! Ringing one more person into the running call (spec 021 B19), from their profile card.

use photon_text::tr;
use std::sync::Arc;

use crate::calls::{Call, CallStatus, CallVm, Joined};
use crate::profiles::ProfileCardVm;
use crate::session::{BoxFuture, Session, SignedIn};
use crate::{Observable, UserId};

/// How asking someone in stands, for the button on their card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RingIn {
    /// They can be rung.
    Offered,
    /// Their devices ring now.
    Ringing,
    /// The homeserver did not take it. They can be rung again.
    Failed,
}

impl RingIn {
    /// The words for it on the card.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Offered => tr!("Ring them into the call"),
            Self::Ringing => tr!("Ringing them\u{2026}"),
            Self::Failed => tr!("They were not rung. Try again?"),
        }
    }

    /// A press rings them now.
    #[must_use]
    pub const fn can_ring(self) -> bool {
        matches!(self, Self::Offered | Self::Failed)
    }
}

/// Whom this user rang into the call and what came of it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RingInVm {
    pub rung: Arc<[(UserId, RingIn)]>,
}

impl RingInVm {
    /// What the open `card` offers while this device is in `call`. `None` when there is nobody
    /// to ring: no call, its person is in it already or is this user, or the call's room is not
    /// known to be theirs too, as someone outside it would never hear of it.
    #[must_use]
    pub fn offer(&self, call: &CallVm, card: &ProfileCardVm) -> Option<RingIn> {
        let up = matches!(
            call.status,
            CallStatus::Connected | CallStatus::Reconnecting { .. }
        );
        let room = call.room.as_ref().filter(|_| up)?;
        let theirs = card.room.as_ref() == Some(room)
            || card.mutual_rooms.iter().any(|mutual| &mutual.id == room);
        let here = call.participants.iter().any(|row| row.user == card.user);
        if card.is_me || here || !theirs {
            return None;
        }
        let rung = self.rung.iter().find(|(user, _)| user == &card.user);
        Some(rung.map_or(RingIn::Offered, |(_, ring)| *ring))
    }
}

/// What the core offers for ringing someone into a call.
pub trait RingInApi: Sized {
    fn ring_in(&self) -> &Observable<RingInVm>;

    /// Ring `user`, a member of the call's room, on all their devices. Nothing is sent while
    /// they ring already. The future sends it and ends when the ringing does.
    fn ring_person(
        &self,
        session: &Session<SignedIn>,
        call: &Call<Joined>,
        user: UserId,
    ) -> BoxFuture<()>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RoomId;
    use crate::calls::{LinkQuality, ParticipantRow};
    use crate::profiles::MutualRoom;

    fn bob() -> UserId {
        UserId::new("@bob:example.org")
    }

    fn call(status: CallStatus, people: &[UserId]) -> CallVm {
        let row = |user: &UserId| ParticipantRow {
            user: user.clone(),
            speaking: false,
            microphone_muted: false,
            deafened: false,
            me: false,
            music: false,
            connection: LinkQuality::Fine,
        };
        CallVm {
            status,
            room: Some(RoomId::new("!call")),
            participants: people.iter().map(row).collect(),
            ..CallVm::default()
        }
    }

    fn card(room: &str) -> ProfileCardVm {
        ProfileCardVm::opening(bob(), Some(RoomId::new(room)), false)
    }

    #[test]
    fn a_member_of_the_calls_room_who_is_not_in_it_can_be_rung() {
        let vm = RingInVm::default();
        let here = call(CallStatus::Connected, &[]);
        assert_eq!(vm.offer(&here, &card("!call")), Some(RingIn::Offered));
        assert_eq!(vm.offer(&here, &card("!other")), None);
        let mut mutual = card("!other");
        mutual.mutual_rooms = Arc::from([MutualRoom {
            id: RoomId::new("!call"),
            name: Arc::from("Call"),
        }]);
        assert_eq!(vm.offer(&here, &mutual), Some(RingIn::Offered));
    }

    #[test]
    fn nobody_is_rung_who_is_here_or_is_the_user_or_without_a_call() {
        let vm = RingInVm::default();
        let with_bob = call(CallStatus::Connected, &[bob()]);
        assert_eq!(vm.offer(&with_bob, &card("!call")), None);
        let idle = call(CallStatus::Idle, &[]);
        assert_eq!(vm.offer(&idle, &card("!call")), None);
        let me = ProfileCardVm {
            is_me: true,
            ..card("!call")
        };
        assert_eq!(vm.offer(&call(CallStatus::Connected, &[]), &me), None);
    }

    #[test]
    fn someone_who_rings_is_not_rung_again() {
        let vm = RingInVm {
            rung: Arc::from([(bob(), RingIn::Ringing)]),
        };
        let offer = vm.offer(&call(CallStatus::Connected, &[]), &card("!call"));
        assert_eq!(offer, Some(RingIn::Ringing));
        assert!(!RingIn::Ringing.can_ring() && RingIn::Failed.can_ring());
    }
}
