//! Who may join a room, and who may read what was said in it before they came.

use std::fmt;
use std::sync::Arc;

use photon_text::tr;

use crate::RoomId;
use crate::keeping::Keeping;

/// Who may join, of what this account can choose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoinChoice {
    /// Only people somebody in the room invites.
    Invited,
    /// People invited, and people whose request to join is accepted.
    Asking,
    Anyone,
}

impl JoinChoice {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Invited => tr!("Only people who are invited"),
            Self::Asking => tr!("People who ask and are let in"),
            Self::Anyone => tr!("Anyone"),
        }
    }
}

/// Who may join a room now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum WhoJoins {
    Chosen(JoinChoice),
    /// Members of spaces somebody chose, elsewhere.
    SpaceMembers,
    /// The same, and people whose request to join is accepted.
    SpaceMembersOrAsking,
    /// The homeserver has not said, or named a rule this client does not know.
    #[default]
    Unknown,
}

impl WhoJoins {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Chosen(choice) => choice.label(),
            Self::SpaceMembers => tr!("Members of chosen spaces"),
            Self::SpaceMembersOrAsking => tr!("Members of chosen spaces, and people who ask"),
            Self::Unknown => tr!("Not known"),
        }
    }

    /// Choosing something else loses which spaces were chosen.
    #[must_use]
    pub const fn names_spaces(self) -> bool {
        matches!(self, Self::SpaceMembers | Self::SpaceMembersOrAsking)
    }
}

/// Who may read a room's messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhoReads {
    /// Everybody, without joining.
    Anyone,
    /// Members, from the room's first message.
    Members,
    /// Members, from when they were invited.
    SinceInvited,
    /// Members, from when they joined.
    SinceJoined,
}

impl WhoReads {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Anyone => tr!("Anyone, without joining"),
            Self::Members => tr!("Members, from the start"),
            Self::SinceInvited => tr!("Members, from when they were invited"),
            Self::SinceJoined => tr!("Members, from when they joined"),
        }
    }
}

/// A space whose members can be let join a room.
#[derive(Clone, PartialEq, Eq)]
pub struct AccessSpace {
    pub space: RoomId,
    /// `None` for one this account is not in.
    pub name: Option<Arc<str>>,
    /// Its members can join now.
    pub let_in: bool,
}

// What a space is called stays out of logs.
impl fmt::Debug for AccessSpace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AccessSpace")
            .field("space", &self.space)
            .field("let_in", &self.let_in)
            .finish_non_exhaustive()
    }
}

/// The spaces let in once `space`'s members are, or no longer are.
#[must_use]
pub fn toggled(spaces: &[AccessSpace], space: &RoomId) -> Vec<RoomId> {
    spaces
        .iter()
        .filter(|one| one.let_in != (one.space == *space))
        .map(|one| one.space.clone())
        .collect()
}

/// Who gets into a room, who reads it, and for how long.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RoomAccess {
    pub joins: WhoJoins,
    /// `None` when the room names a rule this client does not know.
    pub reads: Option<WhoReads>,
    /// This room's version knows requests to join.
    pub takes_requests: bool,
    /// This room's version can let in the members of chosen spaces.
    pub takes_spaces: bool,
    /// How long messages last; `None` on a homeserver that never deletes old ones, or that has
    /// not said.
    pub keeps: Option<Keeping>,
}

impl RoomAccess {
    /// Who can be let join this room, most private first.
    pub fn join_choices(self) -> impl Iterator<Item = JoinChoice> {
        [
            JoinChoice::Invited,
            JoinChoice::Asking,
            JoinChoice::Anyone,
        ]
        .into_iter()
        .filter(move |choice| self.takes_requests || *choice != JoinChoice::Asking)
    }

    /// Who can be let read this room, most private first. Encrypted messages cannot be read
    /// without joining, so `Anyone` is offered only for a room known not to be encrypted.
    pub fn read_choices(self, encrypted: Option<bool>) -> impl Iterator<Item = WhoReads> {
        [
            WhoReads::SinceJoined,
            WhoReads::SinceInvited,
            WhoReads::Members,
            WhoReads::Anyone,
        ]
        .into_iter()
        .filter(move |choice| encrypted == Some(false) || *choice != WhoReads::Anyone)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asking_is_offered_only_where_the_room_takes_requests() {
        let offered = |takes_requests| {
            RoomAccess {
                takes_requests,
                ..RoomAccess::default()
            }
            .join_choices()
            .collect::<Vec<_>>()
        };
        assert_eq!(offered(false), [JoinChoice::Invited, JoinChoice::Anyone]);
        assert_eq!(
            offered(true),
            [JoinChoice::Invited, JoinChoice::Asking, JoinChoice::Anyone]
        );
    }

    #[test]
    fn reading_without_joining_is_offered_only_for_a_room_known_not_to_be_encrypted() {
        let offered = |encrypted| {
            RoomAccess::default()
                .read_choices(encrypted)
                .any(|choice| choice == WhoReads::Anyone)
        };
        assert!(offered(Some(false)));
        assert!(!offered(Some(true)) && !offered(None));
    }

    #[test]
    fn a_toggle_changes_one_space_and_keeps_the_others() {
        let space = |id: &str, let_in| AccessSpace {
            space: RoomId::new(id),
            name: None,
            let_in,
        };
        let spaces = [space("!a", true), space("!b", false), space("!c", true)];
        let after = |id: &str| toggled(&spaces, &RoomId::new(id));
        let ids = |ids: &[&str]| ids.iter().copied().map(RoomId::new).collect::<Vec<_>>();
        assert_eq!(after("!b"), ids(&["!a", "!b", "!c"]));
        assert_eq!(after("!a"), ids(&["!c"]));
    }

    #[test]
    fn only_a_rule_that_names_spaces_loses_them() {
        assert!(WhoJoins::SpaceMembers.names_spaces());
        assert!(WhoJoins::SpaceMembersOrAsking.names_spaces());
        assert!(!WhoJoins::Chosen(JoinChoice::Asking).names_spaces());
        assert!(!WhoJoins::Unknown.names_spaces());
    }
}
