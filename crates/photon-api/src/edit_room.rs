//! Changing a room's name, topic and picture, from its open panel.

use std::fmt;

use crate::session::{BoxFuture, Session, SignedIn};

/// Which of a room's details this account may change.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RoomEditPowers {
    pub name: bool,
    pub topic: bool,
    pub picture: bool,
}

impl RoomEditPowers {
    /// Whether this account may make `edit`.
    #[must_use]
    pub const fn allows(self, edit: &RoomEdit) -> bool {
        match edit {
            RoomEdit::Name(_) => self.name,
            RoomEdit::Topic(_) => self.topic,
            RoomEdit::Picture(_) | RoomEdit::NoPicture => self.picture,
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
}

// What a room is called and about stays out of logs.
impl fmt::Debug for RoomEdit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Name(_) => "Name",
            Self::Topic(_) => "Topic",
            Self::Picture(_) => "Picture",
            Self::NoPicture => "NoPicture",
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
            Self::NotAllowed => "You are not allowed to change that in this room.",
            Self::NotAPicture => "Choose a PNG, JPEG, GIF or WebP picture.",
            Self::DetailsNotRemoved => crate::timeline::DETAILS_NOT_REMOVED,
            Self::Failed => "The change could not be saved. The log has details.",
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
        ];
        let allowed = |powers: RoomEditPowers| edits.clone().map(|edit| powers.allows(&edit));
        let none = RoomEditPowers::default();
        assert_eq!(allowed(none), [false; 4]);
        assert_eq!(
            allowed(RoomEditPowers { name: true, ..none }),
            [true, false, false, false]
        );
        assert_eq!(
            allowed(RoomEditPowers {
                topic: true,
                ..none
            }),
            [false, true, false, false]
        );
        assert_eq!(
            allowed(RoomEditPowers {
                picture: true,
                ..none
            }),
            [false, false, true, true]
        );
    }

    #[test]
    fn a_new_name_stays_out_of_logs() {
        assert_eq!(format!("{:?}", RoomEdit::Name("secret".to_owned())), "Name");
    }
}
