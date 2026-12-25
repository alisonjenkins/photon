//! Moderating someone in a room: removing, banning and unbanning them, and changing their role
//! (spec 015 US13).
//!
//! [`ModerationApi::open_moderation`] goes with a profile card opened from a room. Once the
//! person's place in the room is known, [`ModerationVm`] says what it is and offers the steps
//! the user has the power for, and only those. Every step asks first.

use std::fmt;
use std::sync::Arc;

use crate::observable::Observable;
use crate::rooms::RoomsFailure;
use crate::session::{BoxFuture, Session, SignedIn};
use crate::{RoomId, UserId};

/// A role to give someone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RoomRole {
    Admin,
    Moderator,
    /// Whatever the room gives everyone.
    Member,
}

impl RoomRole {
    /// The roles from the most to the least powerful.
    pub const ALL: [Self; 3] = [Self::Admin, Self::Moderator, Self::Member];

    /// The role, with its article: "an admin".
    #[must_use]
    pub const fn a_name(self) -> &'static str {
        match self {
            Self::Admin => "an admin",
            Self::Moderator => "a moderator",
            Self::Member => "an ordinary member",
        }
    }
}

/// Something the user may do about the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ModerationStep {
    SetRole(RoomRole),
    /// Make them leave. They can come back if the room lets them.
    Remove,
    /// Take back an invite they have not answered.
    TakeBackInvite,
    /// Make them leave and keep them out.
    Ban,
    /// Ban them here and from the other rooms of the same spaces that the user moderates.
    BanEverywhere,
    /// Let them join again.
    Unban,
    /// Let them join again here and in the other rooms of the same spaces that the user moderates.
    UnbanEverywhere,
    /// Delete the messages of theirs that are loaded in the room.
    DeleteMessages,
}

impl ModerationStep {
    /// What the button that asks for it says.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::SetRole(RoomRole::Admin) => "Make admin",
            Self::SetRole(RoomRole::Moderator) => "Make moderator",
            Self::SetRole(RoomRole::Member) => "Make ordinary member",
            Self::Remove => "Remove from room",
            Self::TakeBackInvite => "Take back invite",
            Self::Ban => "Ban from room",
            Self::BanEverywhere => "Ban from whole space",
            Self::Unban => "Lift ban",
            Self::UnbanEverywhere => "Lift ban in whole space",
            Self::DeleteMessages => "Delete recent messages",
        }
    }

    /// What the button that confirms it says.
    #[must_use]
    pub const fn yes(self) -> &'static str {
        match self {
            Self::SetRole(_) => "Change role",
            Self::Remove => "Remove",
            Self::TakeBackInvite => "Take back",
            Self::Ban | Self::BanEverywhere => "Ban",
            Self::Unban | Self::UnbanEverywhere => "Unban",
            Self::DeleteMessages => "Delete",
        }
    }

    /// Whether the user may say why, for the person and the room to read.
    #[must_use]
    pub const fn takes_reason(self) -> bool {
        matches!(self, Self::Remove | Self::Ban | Self::BanEverywhere)
    }
}

/// Why a step cannot be taken back, for the user to know before they confirm.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ModerationWarning {
    /// The user lowers their own role.
    OwnRole,
    /// The person will have as much power as the user.
    Equals,
    /// Messages are deleted, and only those loaded.
    LoadedMessages,
}

impl ModerationWarning {
    /// What the question says.
    #[must_use]
    pub const fn text(self) -> &'static str {
        match self {
            Self::OwnRole => {
                "You cannot undo this. Only someone with a higher role can give yours back, and if nobody has one, it is gone for good."
            }
            Self::Equals => {
                "You cannot undo this. They will have the same role as you, so you cannot take it away again."
            }
            Self::LoadedMessages => {
                "You cannot undo this. It deletes the messages loaded here now. To reach older ones, scroll up in the room first."
            }
        }
    }
}

/// The step the user is being asked to confirm.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModerationAsk {
    pub step: ModerationStep,
    pub warning: Option<ModerationWarning>,
    /// The homeserver is being asked.
    pub busy: bool,
    /// Why the last try did not work.
    pub failure: Option<RoomsFailure>,
}

/// Where someone stands in a room.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RoomStanding {
    /// They made the room, and outrank everyone.
    Creator,
    Role(RoomRole),
    /// They have a power level that is no role's.
    Level(i64),
    Invited,
    Banned,
    Away,
}

impl fmt::Display for RoomStanding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Creator => f.write_str("Creator"),
            Self::Role(RoomRole::Admin) => f.write_str("Admin"),
            Self::Role(RoomRole::Moderator) => f.write_str("Moderator"),
            Self::Role(RoomRole::Member) => f.write_str("Member"),
            Self::Level(level) => write!(f, "Power level {level}"),
            Self::Invited => f.write_str("Invited"),
            Self::Banned => f.write_str("Banned"),
            Self::Away => f.write_str("Not in the room"),
        }
    }
}

/// Someone in a room, and what the user may do about them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModerationVm {
    pub room: RoomId,
    pub room_name: Arc<str>,
    pub user: UserId,
    pub standing: RoomStanding,
    /// What the user has the power to do, roles first. Empty for most people.
    pub steps: Arc<[ModerationStep]>,
    /// How many of their messages [`ModerationStep::DeleteMessages`] would delete.
    pub messages: usize,
    /// How many other rooms [`ModerationStep::BanEverywhere`] and
    /// [`ModerationStep::UnbanEverywhere`] would reach.
    pub elsewhere: usize,
    /// The step being asked about; `None` while there is no question.
    pub asking: Option<ModerationAsk>,
}

impl ModerationVm {
    /// The question for `step` about the person called `name`.
    #[must_use]
    pub fn question(&self, step: ModerationStep, name: &str) -> String {
        let room = &self.room_name;
        let others = match self.elsewhere {
            1 => "1 other room of the same space that you moderate".to_owned(),
            others => format!("{others} other rooms of the same space that you moderate"),
        };
        match step {
            ModerationStep::SetRole(role) => {
                format!("Make {name} {} of {room}?", role.a_name())
            }
            ModerationStep::Remove => format!("Remove {name} from {room}?"),
            ModerationStep::TakeBackInvite => {
                format!("Take back {name}'s invite to {room}?")
            }
            ModerationStep::Ban => format!("Ban {name} from {room}?"),
            ModerationStep::BanEverywhere => {
                format!("Ban {name} from {room} and from {others}?")
            }
            ModerationStep::UnbanEverywhere => {
                format!("Let {name} join {room} and {others} again?")
            }
            ModerationStep::Unban => format!("Let {name} join {room} again?"),
            ModerationStep::DeleteMessages => match self.messages {
                1 => format!("Delete {name}'s message in {room}?"),
                messages => format!("Delete {messages} messages from {name} in {room}?"),
            },
        }
    }
}

/// What the core offers for moderating people.
pub trait ModerationApi: Sized {
    /// The person last opened; `None` while none is, and until their place in the room is known.
    fn moderation(&self) -> &Observable<Option<ModerationVm>>;

    /// Look up `user`'s place in `room`, replacing anyone open. The GUI must run the future.
    /// `None` when `room` is not in the list, or a step is with the homeserver.
    fn open_moderation(
        &self,
        session: &Session<SignedIn>,
        room: RoomId,
        user: UserId,
    ) -> Option<BoxFuture<()>>;

    /// Ask the user to confirm `step`. Ignored unless it is one of [`ModerationVm::steps`].
    fn ask_moderation(&self, step: ModerationStep);

    /// Do the step asked about, with `reason` if the step takes one and it is not blank. When it
    /// succeeds the question closes, and the person's standing and the open member list change
    /// at once. A failure stays on the question. `None` when nothing is asked, or it is already
    /// being done.
    fn confirm_moderation(
        &self,
        session: &Session<SignedIn>,
        reason: &str,
    ) -> Option<BoxFuture<()>>;

    /// Close the question. Ignored while the step is being done.
    fn drop_moderation(&self);

    /// Forget the person. A step already with the homeserver still ends as it would.
    fn close_moderation(&self);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_question_names_the_person_and_the_room() {
        let vm = ModerationVm {
            room: RoomId::new("!a:example.org"),
            room_name: Arc::from("Books"),
            user: UserId::new("@bob:example.org"),
            standing: RoomStanding::Role(RoomRole::Member),
            steps: Arc::new([]),
            messages: 4,
            elsewhere: 2,
            asking: None,
        };
        let roles = RoomRole::ALL.map(ModerationStep::SetRole);
        let others = [
            ModerationStep::Remove,
            ModerationStep::TakeBackInvite,
            ModerationStep::Ban,
            ModerationStep::BanEverywhere,
            ModerationStep::Unban,
            ModerationStep::UnbanEverywhere,
            ModerationStep::DeleteMessages,
        ];
        let mut asked = std::collections::BTreeSet::new();
        for step in roles.into_iter().chain(others) {
            let question = vm.question(step, "Bob");
            assert!(question.contains("Bob") && question.contains("Books"));
            assert!(asked.insert(question), "{step:?} asks what another does");
        }
    }

    #[test]
    fn only_removing_and_banning_take_a_reason() {
        assert!(ModerationStep::Remove.takes_reason());
        assert!(ModerationStep::Ban.takes_reason());
        assert!(ModerationStep::BanEverywhere.takes_reason());
        assert!(!ModerationStep::UnbanEverywhere.takes_reason());
        assert!(!ModerationStep::Unban.takes_reason());
        assert!(!ModerationStep::TakeBackInvite.takes_reason());
        assert!(!ModerationStep::DeleteMessages.takes_reason());
        assert!(!ModerationStep::SetRole(RoomRole::Admin).takes_reason());
    }
}
