//! Which role each thing done in a room needs.

use std::sync::Arc;

use photon_text::tr;

use crate::moderation::RoomRole;

/// Something people do in a room that the room asks a role for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RoomAction {
    SendMessages,
    JoinCalls,
    /// Notify everybody at once, with @room.
    MentionEveryone,
    Invite,
    Pin,
    /// Delete messages other people sent.
    RemoveMessages,
    /// Make people leave. They can come back if the room lets them.
    RemovePeople,
    Ban,
    /// Change the room's name, topic and picture.
    ChangeAbout,
    /// Choose who can join and who can read.
    ChangeAccess,
    /// Change people's roles, and what a role may do.
    ChangeRoles,
}

impl RoomAction {
    /// Every action, from what most people do to what few do.
    pub const ALL: [Self; 11] = [
        Self::SendMessages,
        Self::JoinCalls,
        Self::MentionEveryone,
        Self::Invite,
        Self::Pin,
        Self::RemoveMessages,
        Self::RemovePeople,
        Self::Ban,
        Self::ChangeAbout,
        Self::ChangeAccess,
        Self::ChangeRoles,
    ];

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::SendMessages => tr!("Send messages"),
            Self::JoinCalls => tr!("Join calls"),
            Self::MentionEveryone => tr!("Notify everyone with @room"),
            Self::Invite => tr!("Invite people"),
            Self::Pin => tr!("Pin messages"),
            Self::RemoveMessages => tr!("Delete other people's messages"),
            Self::RemovePeople => tr!("Remove people"),
            Self::Ban => tr!("Ban people"),
            Self::ChangeAbout => tr!("Change the name, topic and picture"),
            Self::ChangeAccess => tr!("Choose who can join and read"),
            Self::ChangeRoles => tr!("Change roles and what they may do"),
        }
    }

    /// Whether it is about messages or calls, which a space has none of.
    #[must_use]
    pub const fn needs_a_chat(self) -> bool {
        matches!(
            self,
            Self::SendMessages
                | Self::JoinCalls
                | Self::MentionEveryone
                | Self::Pin
                | Self::RemoveMessages
        )
    }
}

/// Who may do something.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Needs {
    /// This role, and those above it.
    Role(RoomRole),
    /// People with at least this power level, which is no role's.
    Level(i64),
}

/// Words for who has at least `role`.
#[must_use]
pub fn at_least(role: RoomRole) -> &'static str {
    match role {
        RoomRole::Admin => tr!("Admins"),
        RoomRole::Moderator => tr!("Moderators and admins"),
        RoomRole::Member => tr!("Everyone"),
    }
}

impl Needs {
    #[must_use]
    pub fn label(self) -> String {
        match self {
            Self::Role(role) => at_least(role).to_owned(),
            Self::Level(level) => tr!("Power level {level} and up", level = level),
        }
    }
}

/// Who may do one thing, and who this account can let do it instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomRule {
    pub action: RoomAction,
    pub needs: Needs,
    /// The roles this account can choose, the one it needs now among them, from the most to the
    /// least powerful. Empty when this account cannot change the rule.
    pub choices: Arc<[RoomRole]>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_action_is_listed_once_in_its_own_words() {
        for (at, action) in RoomAction::ALL.iter().enumerate() {
            let rest = RoomAction::ALL.iter().skip(at + 1);
            for other in rest {
                assert_ne!(action, other);
                assert_ne!(action.label(), other.label());
            }
        }
    }

    #[test]
    fn a_level_that_is_no_role_is_not_worded_as_one() {
        assert_eq!(Needs::Level(75).label(), "Power level 75 and up");
        assert_eq!(Needs::Role(RoomRole::Member).label(), "Everyone");
    }
}
