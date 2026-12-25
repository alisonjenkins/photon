//! Inviting someone to a room, from its open panel (spec 021 T043).

use std::collections::HashMap;
use std::fmt;

use crate::UserId;
use crate::session::{BoxFuture, Session, SignedIn};

/// The longest message with an invite; Photon shows no more of one.
pub const INVITE_MESSAGE_CHARS: usize = 300;

/// How the panel's last invite stands.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum InviteState {
    /// Nobody was invited since the panel opened.
    #[default]
    Idle,
    Sending(UserId),
    Sent(UserId),
    Failed(UserId, InviteFailure),
}

impl InviteState {
    /// What the panel says about the invite.
    #[must_use]
    pub fn line(&self) -> Option<String> {
        match self {
            Self::Idle => None,
            Self::Sending(user) => Some(format!("Inviting {user}…")),
            Self::Sent(user) => Some(format!("{user} is invited.")),
            Self::Failed(user, why) => Some(match why {
                InviteFailure::NotAllowed => why.to_string(),
                _ => format!("{user} {why}"),
            }),
        }
    }
}

/// Why someone was not invited. Except for [`Self::NotAllowed`], the `Display` text follows
/// their user id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InviteFailure {
    /// This account does not have the power. Never sent to the homeserver.
    NotAllowed,
    /// They are in the room or were invited before.
    AlreadyThere,
    Banned,
    Failed,
}

impl fmt::Display for InviteFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotAllowed => "You are not allowed to invite people to this room.",
            Self::AlreadyThere => "is already in this room or invited to it.",
            Self::Banned => "is banned from this room.",
            Self::Failed => "could not be invited. The log has details.",
        })
    }
}

impl std::error::Error for InviteFailure {}

/// How somebody already stands with a room, so that an invite would do nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlreadyThere {
    Joined,
    Invited,
}

impl AlreadyThere {
    /// What the search says beside them.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Joined => "In the room",
            Self::Invited => "Invited",
        }
    }
}

/// Everyone who has joined a room or is invited to it.
pub type WhoIsThere = HashMap<UserId, AlreadyThere>;

/// Inviting people to the room whose panel is open ([`crate::room_info::RoomInfoApi`]).
pub trait InviteApi: Sized {
    /// Invite `user` to the panel's room, with `message` unless it is blank. Resolves whether the invite was sent; the panel says
    /// so, or what went wrong.
    ///
    /// `None` when no panel is open, its room has not been read, an invite is still being sent,
    /// or this account may not invite, which the panel says.
    fn invite(
        &self,
        session: &Session<SignedIn>,
        user: UserId,
        message: &str,
    ) -> Option<BoxFuture<bool>>;

    /// Read who has joined the panel's room or is invited to it, for the search for people to
    /// invite. The panel's [`there`](crate::room_info::RoomInfoVm::there) has them after.
    ///
    /// `None` when no panel is open or its room has not been read.
    fn read_who_is_there(&self, session: &Session<SignedIn>) -> Option<BoxFuture<()>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_names_who_it_is_about() {
        let bob = || UserId::new("@bob:example.org");
        assert_eq!(InviteState::Idle.line(), None);
        for state in [
            InviteState::Sending(bob()),
            InviteState::Sent(bob()),
            InviteState::Failed(bob(), InviteFailure::AlreadyThere),
            InviteState::Failed(bob(), InviteFailure::Banned),
            InviteState::Failed(bob(), InviteFailure::Failed),
        ] {
            let line = state.line();
            assert!(
                line.as_deref()
                    .is_some_and(|line| line.contains("@bob:example.org")),
                "{line:?}"
            );
        }
        let refused = InviteState::Failed(bob(), InviteFailure::NotAllowed);
        assert!(refused.line().is_some_and(|line| line.starts_with("You ")));
    }
}
