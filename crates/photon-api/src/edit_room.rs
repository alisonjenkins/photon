//! Changing a room's name, topic and picture and who gets in, from its open panel.

use photon_text::tr;
use std::fmt;

use crate::RoomId;
use crate::keeping::KeepFor;
use crate::moderation::RoomRole;
use crate::room_access::{JoinChoice, WhoReads};
use crate::room_rules::RoomAction;
use crate::session::{BoxFuture, Session, SignedIn};

/// Which of a room's details this account may change.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is one independent power, not a state"
)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RoomEditPowers {
    pub name: bool,
    pub topic: bool,
    pub picture: bool,
    /// Who may join.
    pub joins: bool,
    /// Who may read what was said.
    pub reads: bool,
    /// Which role an action needs. Each rule says to which roles it can be given.
    pub rules: bool,
    /// The addresses it goes by, and its place in the public room list
    /// ([`crate::addresses`]).
    pub addresses: bool,
    /// How long messages last.
    pub keeps: bool,
}

impl RoomEditPowers {
    /// Whether this account may make `edit`.
    #[must_use]
    pub const fn allows(self, edit: &RoomEdit) -> bool {
        match edit {
            RoomEdit::Name(_) => self.name,
            RoomEdit::Topic(_) => self.topic,
            RoomEdit::Picture(_) | RoomEdit::NoPicture => self.picture,
            RoomEdit::Joins(_) | RoomEdit::JoinsFrom(_) => self.joins,
            RoomEdit::Reads(_) => self.reads,
            RoomEdit::Needs(..) => self.rules,
            RoomEdit::Keeps(_) => self.keeps,
        }
    }
}

/// One change to a room.
#[derive(Clone, PartialEq, Eq)]
pub enum RoomEdit {
    /// A blank name takes the name away.
    Name(String),
    /// A blank topic takes the topic away.
    Topic(String),
    /// The bytes of a PNG, JPEG, GIF or WebP file.
    Picture(Vec<u8>),
    NoPicture,
    /// Who may join.
    Joins(JoinChoice),
    /// The members of these spaces may join, besides people who are invited; with none, only
    /// those. People who may ask to join still may.
    JoinsFrom(Vec<RoomId>),
    /// Who may read messages sent from now on.
    Reads(WhoReads),
    /// Which role this action needs.
    Needs(RoomAction, RoomRole),
    /// How long messages last, also those already sent.
    Keeps(KeepFor),
}

impl RoomEdit {
    /// What to tell the user before an edit that lets strangers in or deletes messages; `None`
    /// for any other.
    #[must_use]
    pub fn warning(&self) -> Option<&'static str> {
        match self {
            Self::Joins(JoinChoice::Anyone) => {
                Some(tr!("Anyone who finds this room will be able to join it."))
            }
            Self::Reads(WhoReads::Anyone) => Some(
                tr!("Anyone will be able to read messages sent from now on, without joining."),
            ),
            Self::Keeps(KeepFor::Always) => None,
            Self::Keeps(_) => Some(
                tr!("The homeserver will delete every message older than this for everyone, also those already sent. You cannot undo that. Other homeservers and people's devices may keep their copies."),
            ),
            _ => None,
        }
    }
}

// What a room is called and about stays out of logs.
impl fmt::Debug for RoomEdit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Name(_) => tr!("Name"),
            Self::Topic(_) => tr!("Topic"),
            Self::Picture(_) => tr!("Picture"),
            Self::NoPicture => "NoPicture",
            Self::Joins(_) => "Joins",
            Self::JoinsFrom(_) => "JoinsFrom",
            Self::Reads(_) => "Reads",
            Self::Needs(..) => "Needs",
            Self::Keeps(_) => "Keeps",
        })
    }
}

/// Why a room was not changed. The `Display` text is what the user reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoomEditFailure {
    /// This account does not have the power. Never sent to the homeserver.
    NotAllowed,
    /// The file is not a picture other clients show. Never sent to the homeserver.
    NotAPicture,
    /// The place it was taken could not be removed from the picture. Nothing was sent.
    DetailsNotRemoved,
    Failed,
}

impl fmt::Display for RoomEditFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotAllowed => tr!("You are not allowed to change that in this room."),
            Self::NotAPicture => tr!("Choose a PNG, JPEG, GIF or WebP picture."),
            Self::DetailsNotRemoved => tr(crate::timeline::DETAILS_NOT_REMOVED),
            Self::Failed => tr!("The change could not be saved. The log has details."),
        })
    }
}

impl std::error::Error for RoomEditFailure {}

/// Changing the room whose panel is open ([`crate::room_info::RoomInfoApi`]).
pub trait EditRoomApi: Sized {
    /// Make `edits` to the panel's room, in order, stopping at the first that fails. An edit
    /// that changes nothing is not sent. Resolves whether all were made; the panel says what
    /// went wrong, and shows a change once the homeserver reports it.
    ///
    /// `None` when no panel is open, its room has not been read, a change is still being
    /// saved, or an edit is refused before it is sent, which the panel says.
    fn edit_room(
        &self,
        session: &Session<SignedIn>,
        edits: Vec<RoomEdit>,
    ) -> Option<BoxFuture<bool>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_power_allows_only_its_own_edits() {
        let edits = [
            RoomEdit::Name(String::new()),
            RoomEdit::Topic(String::new()),
            RoomEdit::Picture(Vec::new()),
            RoomEdit::NoPicture,
            RoomEdit::Joins(JoinChoice::Invited),
            RoomEdit::Reads(WhoReads::Members),
            RoomEdit::Needs(RoomAction::Ban, RoomRole::Admin),
            RoomEdit::Keeps(KeepFor::Day),
        ];
        let allowed = |powers: RoomEditPowers| edits.clone().map(|edit| powers.allows(&edit));
        let none = RoomEditPowers::default();
        assert_eq!(allowed(none), [false; 8]);
        assert_eq!(
            allowed(RoomEditPowers { name: true, ..none }),
            [true, false, false, false, false, false, false, false]
        );
        assert_eq!(
            allowed(RoomEditPowers {
                topic: true,
                ..none
            }),
            [false, true, false, false, false, false, false, false]
        );
        assert_eq!(
            allowed(RoomEditPowers {
                picture: true,
                ..none
            }),
            [false, false, true, true, false, false, false, false]
        );
        assert_eq!(
            allowed(RoomEditPowers {
                joins: true,
                ..none
            }),
            [false, false, false, false, true, false, false, false]
        );
        assert_eq!(
            allowed(RoomEditPowers {
                reads: true,
                ..none
            }),
            [false, false, false, false, false, true, false, false]
        );
        assert_eq!(
            allowed(RoomEditPowers {
                rules: true,
                ..none
            }),
            [false, false, false, false, false, false, true, false]
        );
        assert_eq!(
            allowed(RoomEditPowers {
                keeps: true,
                ..none
            }),
            [false, false, false, false, false, false, false, true]
        );
    }

    #[test]
    fn only_letting_strangers_in_and_deleting_messages_is_warned_about() {
        assert!(RoomEdit::Keeps(KeepFor::Year).warning().is_some());
        assert!(RoomEdit::Joins(JoinChoice::Anyone).warning().is_some());
        assert!(RoomEdit::Reads(WhoReads::Anyone).warning().is_some());
        for edit in [
            RoomEdit::Joins(JoinChoice::Invited),
            RoomEdit::Joins(JoinChoice::Asking),
            RoomEdit::JoinsFrom(vec![RoomId::new("!space:example.org")]),
            RoomEdit::Reads(WhoReads::Members),
            RoomEdit::Keeps(KeepFor::Always),
            RoomEdit::NoPicture,
        ] {
            assert_eq!(edit.warning(), None, "{edit:?}");
        }
    }

    #[test]
    fn a_new_name_stays_out_of_logs() {
        assert_eq!(format!("{:?}", RoomEdit::Name("secret".to_owned())), "Name");
    }
}
