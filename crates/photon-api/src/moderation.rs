//! Moderating someone in a room: removing, banning and unbanning them, and changing their role
//! (spec 015 US13).
//!
//! [`ModerationApi::open_moderation`] goes with a profile card opened from a room. Once the
//! person's place in the room is known, [`ModerationVm`] says what it is and offers the steps
//! the user has the power for, and only those. Every step asks first.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use photon_text::tr;
use photon_text::trn;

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
}

/// How long to time someone out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TimeoutLength {
    TenMinutes,
    Hour,
    Day,
    Week,
}

impl TimeoutLength {
    /// The lengths, the shortest first.
    pub const ALL: [Self; 4] = [Self::TenMinutes, Self::Hour, Self::Day, Self::Week];

    /// "10 minutes".
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::TenMinutes => tr!("10 minutes"),
            Self::Hour => tr!("1 hour"),
            Self::Day => tr!("1 day"),
            Self::Week => tr!("1 week"),
        }
    }

    #[must_use]
    pub const fn duration(self) -> Duration {
        match self {
            Self::TenMinutes => Duration::from_mins(10),
            Self::Hour => Duration::from_hours(1),
            Self::Day => Duration::from_hours(24),
            Self::Week => Duration::from_hours(7 * 24),
        }
    }
}

/// Something the user may do about the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ModerationStep {
    SetRole(RoomRole),
    /// Let them only read for a while. Offered with one length; any other can be asked about.
    TimeOut(TimeoutLength),
    /// End that now.
    EndTimeout,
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
    pub fn label(self) -> &'static str {
        match self {
            Self::SetRole(RoomRole::Admin) => tr!("Make admin"),
            Self::SetRole(RoomRole::Moderator) => tr!("Make moderator"),
            Self::SetRole(RoomRole::Member) => tr!("Make ordinary member"),
            Self::TimeOut(_) => tr!("Time out…"),
            Self::EndTimeout => tr!("End timeout"),
            Self::Remove => tr!("Remove from room"),
            Self::TakeBackInvite => tr!("Take back invite"),
            Self::Ban => tr!("Ban from room"),
            Self::BanEverywhere => tr!("Ban from whole space"),
            Self::Unban => tr!("Lift ban"),
            Self::UnbanEverywhere => tr!("Lift ban in whole space"),
            Self::DeleteMessages => tr!("Delete recent messages"),
        }
    }

    /// What the button that confirms it says.
    #[must_use]
    pub fn yes(self) -> &'static str {
        match self {
            Self::SetRole(_) => tr!("Change role"),
            Self::TimeOut(_) => tr!("Time out"),
            Self::EndTimeout => tr!("End timeout"),
            Self::Remove => tr!("Remove"),
            Self::TakeBackInvite => tr!("Take back"),
            Self::Ban | Self::BanEverywhere => tr!("Ban"),
            Self::Unban | Self::UnbanEverywhere => tr!("Unban"),
            Self::DeleteMessages => tr!("Delete"),
        }
    }

    /// Whether the user may say why, for the person and the room to read.
    #[must_use]
    pub const fn takes_reason(self) -> bool {
        matches!(self, Self::Remove | Self::Ban | Self::BanEverywhere)
    }
}

/// What the user has to know about a step before they confirm it, such as why it cannot be
/// taken back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ModerationWarning {
    /// The user lowers their own role.
    OwnRole,
    /// The person will have as much power as the user.
    Equals,
    /// Messages are deleted, and only those loaded.
    LoadedMessages,
    /// Photon has to run somewhere for a timeout to end.
    EndsWithPhoton,
}

impl ModerationWarning {
    /// What the question says.
    #[must_use]
    pub fn text(self) -> &'static str {
        match self {
            Self::OwnRole => {
                tr!("You cannot undo this. Only someone with a higher role can give yours back, and if nobody has one, it is gone for good.")
            }
            Self::Equals => {
                tr!("You cannot undo this. They will have the same role as you, so you cannot take it away again.")
            }
            Self::LoadedMessages => {
                tr!("You cannot undo this. It deletes the messages loaded here now. To reach older ones, scroll up in the room first.")
            }
            Self::EndsWithPhoton => {
                tr!("They can read, but not write or join calls. Photon ends it on any of your devices; if it runs on none then, it ends when you next open it.")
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
            Self::Creator => f.write_str(tr!("Creator")),
            Self::Role(RoomRole::Admin) => f.write_str(tr!("Admin")),
            Self::Role(RoomRole::Moderator) => f.write_str(tr!("Moderator")),
            Self::Role(RoomRole::Member) => f.write_str(tr!("Member")),
            Self::Level(level) => write!(f, "{}", tr!("Power level {level}", level = level)),
            Self::Invited => f.write_str(tr!("Invited")),
            Self::Banned => f.write_str(tr!("Banned")),
            Self::Away => f.write_str(tr!("Not in the room")),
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
    /// Until when the user timed them out: "Friday 25 December 2026 at 09:00".
    pub timed_out: Option<Arc<str>>,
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
        match step {
            ModerationStep::SetRole(RoomRole::Admin) => {
                tr!("Make {name} an admin of {room}?", name = name, room = room)
            }
            ModerationStep::SetRole(RoomRole::Moderator) => {
                tr!("Make {name} a moderator of {room}?", name = name, room = room)
            }
            ModerationStep::SetRole(RoomRole::Member) => {
                tr!("Make {name} an ordinary member of {room}?", name = name, room = room)
            }
            ModerationStep::TimeOut(length) => {
                tr!(
                    "Time {name} out of {room} for {length}?",
                    name = name,
                    room = room,
                    length = length.name()
                )
            }
            ModerationStep::EndTimeout => tr!("Let {name} write in {room} again?", name = name, room = room),
            ModerationStep::Remove => tr!("Remove {name} from {room}?", name = name, room = room),
            ModerationStep::TakeBackInvite => {
                tr!("Take back {name}'s invite to {room}?", name = name, room = room)
            }
            ModerationStep::Ban => tr!("Ban {name} from {room}?", name = name, room = room),
            ModerationStep::BanEverywhere => {
                trn!(
                    self.elsewhere,
                    "Ban {name} from {room} and from 1 other room of the same space that you moderate?",
                    "Ban {name} from {room} and from {n} other rooms of the same space that you moderate?",
                    name = name,
                    room = room
                )
            }
            ModerationStep::UnbanEverywhere => {
                trn!(
                    self.elsewhere,
                    "Let {name} join {room} and 1 other room of the same space that you moderate again?",
                    "Let {name} join {room} and {n} other rooms of the same space that you moderate again?",
                    name = name,
                    room = room
                )
            }
            ModerationStep::Unban => tr!("Let {name} join {room} again?", name = name, room = room),
            ModerationStep::DeleteMessages => trn!(
                self.messages,
                "Delete {name}'s message in {room}?",
                "Delete {n} messages from {name} in {room}?",
                name = name,
                room = room
            ),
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

    /// Ask the user to confirm `step`. Ignored unless it is one of [`ModerationVm::steps`], or
    /// another length of a timeout that is.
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

    /// Read whom the user timed out. A GUI asks once someone signs in.
    fn read_timeouts(&self, session: &Session<SignedIn>) -> BoxFuture<()>;

    /// How long until [`Self::end_timeouts`] should be called; `None` while nobody is timed
    /// out. Ask again after each call, after a step, and after [`Self::read_timeouts`].
    fn next_timeout(&self) -> Option<Duration>;

    /// Let those write again whose timeout is over.
    fn end_timeouts(&self, session: &Session<SignedIn>) -> BoxFuture<()>;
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
            timed_out: None,
            steps: Arc::new([]),
            messages: 4,
            elsewhere: 2,
            asking: None,
        };
        let roles = RoomRole::ALL.map(ModerationStep::SetRole);
        let lengths = TimeoutLength::ALL.map(ModerationStep::TimeOut);
        let others = [
            ModerationStep::EndTimeout,
            ModerationStep::Remove,
            ModerationStep::TakeBackInvite,
            ModerationStep::Ban,
            ModerationStep::BanEverywhere,
            ModerationStep::Unban,
            ModerationStep::UnbanEverywhere,
            ModerationStep::DeleteMessages,
        ];
        let mut asked = std::collections::BTreeSet::new();
        for step in roles.into_iter().chain(lengths).chain(others) {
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
