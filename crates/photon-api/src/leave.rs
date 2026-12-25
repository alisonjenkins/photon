//! Leaving a room: the card that asks first, and what it warns about (spec 021 T041).
//!
//! [`LeaveApi::ask_leave`] opens the card at once and looks up who else is in the room, so it
//! can warn when the user is its last admin or its last member. [`LeaveApi::confirm_leave`]
//! leaves, once that is known.

use std::sync::Arc;

use photon_text::tr;

use crate::RoomId;
use crate::UserId;
use crate::observable::Observable;
use crate::rooms::RoomsFailure;
use crate::session::{BoxFuture, Session, SignedIn};

/// The worst thing leaving a room does, for the card to say before the user confirms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LeaveWarning {
    /// Nobody would be left in the room, so nobody could let the user back in.
    LastMember,
    /// It is a direct chat.
    Direct,
    /// The user is its only admin, and other people stay behind.
    LastAdmin,
    /// Who else is in the room could not be read, so it is not known whether one of the others holds.
    Unchecked,
}

impl LeaveWarning {
    /// What the card says.
    #[must_use]
    pub fn text(self) -> &'static str {
        match self {
            Self::LastMember => {
                tr!("You are the only person here. If you leave, nobody can join again, not even you.")
            }
            Self::Direct => {
                tr!("This is a direct chat. You will stop getting its messages, and can only come back if you are invited.")
            }
            Self::LastAdmin => tr!("You are the only admin. If you leave, nobody can manage this room."),
            Self::Unchecked => {
                tr!("Photon could not check who else is in this room. You may be its only admin.")
            }
        }
    }
}

/// Someone the only admin can make an admin before leaving.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heir {
    /// Shown with the name.
    pub user: UserId,
    /// On one line.
    pub name: Arc<str>,
}

/// The open leave card.
#[derive(Debug, Clone, PartialEq, Eq)]
// `in_call` is about the room and the others are requests under way, each on its own.
#[allow(clippy::struct_excessive_bools)]
pub struct LeaveVm {
    pub room: RoomId,
    pub name: Arc<str>,
    /// Who else is in the room is being read; the room cannot be left until that ends.
    pub checking: bool,
    /// What to warn about. `None` while checking, and when leaving costs nothing more.
    pub warning: Option<LeaveWarning>,
    /// Who can be made an admin first, those with the most power in the room leading. Only with
    /// [`LeaveWarning::LastAdmin`], and only the first few.
    pub heirs: Arc<[Heir]>,
    /// Who was made an admin from this card.
    pub new_admin: Option<Heir>,
    /// Someone is being made an admin.
    pub handing_over: bool,
    /// The user is in this room's call, which ends for them first.
    pub in_call: bool,
    /// The homeserver is being asked.
    pub busy: bool,
    /// Why the last try did not leave.
    pub failure: Option<RoomsFailure>,
}

impl LeaveVm {
    /// Whether the user may confirm now.
    #[must_use]
    pub const fn can_confirm(&self) -> bool {
        !self.checking && !self.busy && !self.handing_over
    }
}

/// What the core offers for leaving rooms.
pub trait LeaveApi: Sized {
    /// The open leave card; `None` while none is open.
    fn leaving(&self) -> &Observable<Option<LeaveVm>>;

    /// Open the card for `room`, replacing one that is not already leaving. It shows at once;
    /// the future reads who else is in the room, and the GUI must run it. `None` when `room` is
    /// not in the list, or a leave is running.
    fn ask_leave(&self, session: &Session<SignedIn>, room: RoomId) -> Option<BoxFuture<()>>;

    /// Leave the card's room. When it succeeds the card closes, the room goes from the list,
    /// and it is no longer the open room. A failure stays on the card. `None` unless
    /// [`LeaveVm::can_confirm`]. Nothing is asked of the homeserver until the future runs, so a
    /// GUI that holds this room's call leaves the call first and then runs it.
    fn confirm_leave(
        &self,
        session: &Session<SignedIn>,
    ) -> Option<BoxFuture<Result<RoomId, RoomsFailure>>>;

    /// Make `user`, one of [`LeaveVm::heirs`], an admin of the card's room. The card stays open:
    /// it stops warning, or says why that failed. `None` for anyone else, or unless
    /// [`LeaveVm::can_confirm`].
    fn hand_over(&self, session: &Session<SignedIn>, user: &UserId) -> Option<BoxFuture<()>>;

    /// Close the card and stay in the room. Ignored while the room is being left.
    fn keep_room(&self);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card() -> LeaveVm {
        LeaveVm {
            room: RoomId::new("!a:example.org"),
            name: Arc::from("A"),
            checking: false,
            warning: None,
            heirs: Arc::default(),
            new_admin: None,
            handing_over: false,
            in_call: false,
            busy: false,
            failure: None,
        }
    }

    #[test]
    fn a_card_can_be_confirmed_once_checked_and_until_it_leaves() {
        assert!(card().can_confirm());
        assert!(
            !LeaveVm {
                checking: true,
                ..card()
            }
            .can_confirm()
        );
        assert!(
            !LeaveVm {
                busy: true,
                ..card()
            }
            .can_confirm()
        );
    }

    #[test]
    fn each_warning_says_something_of_its_own() {
        for (warning, words) in [
            (LeaveWarning::LastMember, "only person"),
            (LeaveWarning::Direct, "direct chat"),
            (LeaveWarning::LastAdmin, "only admin. If"),
            (LeaveWarning::Unchecked, "could not check"),
        ] {
            assert!(warning.text().contains(words), "{warning:?}");
        }
    }
}
