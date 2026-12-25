//! The room panel: what a room is, beside its messages.
//!
//! The panel shows a room's name, topic, picture, encryption and how many people are in it.
//! It opens at once with what the room list knows, and a read fills in the rest. While it is
//! open a GUI follows it: each [`RoomInfoApi::follow_room_info`] future ends at the room's next
//! change, so nothing polls. One panel is open at a time.

use std::sync::Arc;

use photon_text::tr;
use photon_text::trn;

use crate::addresses::AddressesVm;
use crate::edit_room::{RoomEditFailure, RoomEditPowers};
use crate::invite::InviteState;
use crate::invite::WhoIsThere;
use crate::join_requests::JoinRequestsVm;
use crate::room_access::{AccessSpace, RoomAccess, WhoReads};
use crate::room_notify::RoomAlerts;
use crate::room_notify::RoomNotify;
use crate::room_rules::RoomRule;
use crate::session::{BoxFuture, Session, SignedIn};
use crate::{Observable, RoomId};

/// The open room panel.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is one independent fact about the room or the panel, not a state"
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomInfoVm {
    pub room: RoomId,
    pub name: Arc<str>,
    /// `None` when the room has no topic, and until the room is read.
    pub topic: Option<Arc<str>>,
    /// An `mxc://` URI.
    pub avatar: Option<Arc<str>>,
    /// Whether messages are end-to-end encrypted; `None` while that is not known.
    pub encrypted: Option<bool>,
    /// Who may join and read; `None` until the room is read.
    pub access: Option<RoomAccess>,
    /// The spaces whose members can be let join: those this account is in that hold the room,
    /// and any others let in now. Empty where the room cannot let them in.
    pub spaces: Arc<[AccessSpace]>,
    /// Which role each action needs; empty until the room is read.
    pub rules: Arc<[RoomRule]>,
    /// The room's addresses, once the user asks for them.
    pub addresses: AddressesVm,
    /// How many people have joined; `None` until the room is read.
    pub people: Option<u64>,
    /// How many bots that keep the room going have joined, such as a bridge's; `people` leaves
    /// them out.
    pub bots: u64,
    /// A direct chat with one person.
    pub direct: bool,
    /// The room has not been read yet.
    pub loading: bool,
    /// The room could not be read; the panel shows what it had.
    pub failed: bool,
    /// What this account may change; nothing until the room is read.
    pub may: RoomEditPowers,
    /// A change is being saved.
    pub saving: bool,
    /// Why the last change was not saved.
    pub save_failure: Option<RoomEditFailure>,
    /// This account may invite people; `false` until the room is read.
    pub may_invite: bool,
    /// How the last invite from this panel stands.
    pub invite: InviteState,
    /// Who has joined or is invited; empty until [`InviteApi::read_who_is_there`] has read it.
    ///
    /// [`InviteApi::read_who_is_there`]: crate::invite::InviteApi::read_who_is_there
    pub there: Arc<WhoIsThere>,
    /// The people who ask to join.
    pub requests: JoinRequestsVm,
    /// Which messages notify; `None` until the room is read. A choice shows before it is
    /// saved, and goes back if it could not be.
    pub notify: Option<RoomNotify>,
    /// That choice is being saved.
    pub notify_saving: bool,
    /// The last choice could not be saved.
    pub notify_failed: bool,
    /// How this device tells about its messages.
    pub alerts: RoomAlerts,
}

impl RoomInfoVm {
    /// What the panel says about the room's encryption.
    #[must_use]
    pub fn encryption_line(&self) -> &'static str {
        match self.encrypted {
            Some(true) => tr!("Messages are end-to-end encrypted."),
            Some(false) => tr!("Messages are not encrypted."),
            None => tr!("Not known yet whether messages are encrypted."),
        }
    }

    /// What somebody invited now gets to read; `None` while the room's rule is not known.
    ///
    /// Earlier encrypted messages open only with keys. This account sends the ones it has along
    /// with an invite, so the note promises nothing there. They cannot go with one that has a
    /// message.
    #[must_use]
    pub fn invite_note(&self, with_message: bool) -> Option<&'static str> {
        Some(match (self.access?.reads?, self.encrypted) {
            (WhoReads::SinceJoined, _) => {
                tr!("People you invite can read only what is sent after they join.")
            }
            (WhoReads::SinceInvited, _) => {
                tr!("People you invite can read only what is sent after you invite them.")
            }
            (WhoReads::Members | WhoReads::Anyone, Some(false)) => {
                tr!("People you invite can read earlier messages.")
            }
            (WhoReads::Members | WhoReads::Anyone, _) if with_message => {
                tr!("People you invite with a message cannot read earlier messages. Without one, they may be able to.")
            }
            (WhoReads::Members | WhoReads::Anyone, _) => {
                tr!("People you invite may be able to read earlier messages.")
            }
        })
    }

    /// How many people, and bots, are in the room, in words; `None` until that is known.
    #[must_use]
    pub fn people_line(&self) -> Option<String> {
        let people = trn!(self.people?, tr!("1 person"), "{n} people");
        Some(if self.bots == 0 {
            people
        } else {
            trn!(self.bots, "{people} and 1 bot", "{people} and {n} bots", people = people)
        })
    }
}

/// What the core offers for the room panel.
pub trait RoomInfoApi: Sized {
    /// The open panel; `None` while none is open.
    fn room_info(&self) -> &Observable<Option<RoomInfoVm>>;

    /// Open `room`'s panel, replacing any open one. It shows at once; the GUI runs the future
    /// to fill it, and follows it ([`Self::follow_room_info`]) once that resolves `true`.
    ///
    /// `None` when the room is not in the room list; nothing opens then.
    fn open_room_info(&self, session: &Session<SignedIn>, room: RoomId) -> Option<BoxFuture<bool>>;

    /// Wait for the open panel's room to change, then show the change. Resolves `true` when it
    /// did, and the GUI follows again; `false` when the panel closed or the room can no longer
    /// be read, and the GUI stops. `None` when no panel is open, its room has not been read, or
    /// it is already followed.
    fn follow_room_info(&self) -> Option<BoxFuture<bool>>;

    /// Close the open panel and stop following its room.
    fn close_room_info(&self);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vm() -> RoomInfoVm {
        RoomInfoVm {
            room: RoomId::new("!room:example.org"),
            name: Arc::from("General"),
            topic: None,
            avatar: None,
            encrypted: None,
            access: None,
            spaces: Arc::default(),
            rules: Arc::default(),
            addresses: AddressesVm::default(),
            people: None,
            bots: 0,
            direct: false,
            loading: true,
            failed: false,
            may: RoomEditPowers::default(),
            saving: false,
            save_failure: None,
            may_invite: false,
            invite: InviteState::Idle,
            there: Arc::default(),
            requests: JoinRequestsVm::default(),
            notify: None,
            notify_saving: false,
            notify_failed: false,
            alerts: RoomAlerts::default(),
        }
    }

    #[test]
    fn people_are_counted_in_words_once_known() {
        let line = |people| RoomInfoVm { people, ..vm() }.people_line();
        assert_eq!(line(None), None);
        assert_eq!(line(Some(1)).as_deref(), Some("1 person"));
        assert_eq!(line(Some(2)).as_deref(), Some("2 people"));
    }

    #[test]
    fn bots_are_counted_apart_from_people() {
        let line = |bots| {
            let people = Some(2);
            RoomInfoVm { people, bots, ..vm() }.people_line()
        };
        assert_eq!(line(1).as_deref(), Some("2 people and 1 bot"));
        assert_eq!(line(3).as_deref(), Some("2 people and 3 bots"));
        let unread = RoomInfoVm { bots: 1, ..vm() };
        assert_eq!(unread.people_line(), None);
    }

    #[test]
    fn unknown_encryption_is_never_worded_as_encrypted_or_not() {
        let line = |encrypted| RoomInfoVm { encrypted, ..vm() }.encryption_line();
        assert_ne!(line(None), line(Some(true)));
        assert_ne!(line(None), line(Some(false)));
        assert_ne!(line(Some(true)), line(Some(false)));
    }

    #[test]
    fn someone_inviting_hears_what_the_other_gets_to_read() {
        let note = |reads, encrypted| {
            RoomInfoVm {
                encrypted,
                access: Some(RoomAccess {
                    reads,
                    ..RoomAccess::default()
                }),
                ..vm()
            }
            .invite_note(false)
            .unwrap_or_default()
        };
        for encrypted in [None, Some(false), Some(true)] {
            assert!(note(Some(WhoReads::SinceJoined), encrypted).contains("after they join"));
            assert!(
                note(Some(WhoReads::SinceInvited), encrypted).contains("after you invite them")
            );
            assert_eq!(note(None, encrypted), "", "a rule nobody knows was explained");
        }
        for reads in [WhoReads::Members, WhoReads::Anyone] {
            assert!(note(Some(reads), Some(false)).contains("can read earlier"));
            for encrypted in [None, Some(true)] {
                assert!(note(Some(reads), encrypted).contains("may be able to read earlier"));
            }
        }
        assert_eq!(vm().invite_note(false), None, "the room is not read yet");
    }

    #[test]
    fn a_message_with_an_invite_costs_only_earlier_encrypted_messages() {
        let changes = |reads, encrypted| {
            let vm = RoomInfoVm {
                encrypted,
                access: Some(RoomAccess {
                    reads: Some(reads),
                    ..RoomAccess::default()
                }),
                ..vm()
            };
            vm.invite_note(true) != vm.invite_note(false)
        };
        assert!(changes(WhoReads::Members, Some(true)) && changes(WhoReads::Anyone, None));
        assert!(!changes(WhoReads::Members, Some(false)));
        assert!(!changes(WhoReads::SinceInvited, Some(true)));
    }
}
