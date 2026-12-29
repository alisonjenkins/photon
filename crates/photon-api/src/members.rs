//! A room's member list (spec 018 US2, spec 015 US2).
//!
//! The list groups the room's joined members by role, as Discord does: admins, then
//! moderators, then everyone else, then the room's bots, each group sorted by name. Clicking a member opens their
//! profile card through [`ProfilesApi`](crate::profiles::ProfilesApi). One list is open at a
//! time.

use std::sync::Arc;

use photon_text::tr;

use crate::profiles::Presence;
use crate::session::{BoxFuture, Session, SignedIn};
use crate::{Observable, RoomId, UserId};

/// Which group a member is listed under.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MemberGroup {
    /// Power level 100 or more, and room creators.
    Admins,
    /// Power level 50 to 99.
    Moderators,
    Members,
    /// Not people: the bots that keep the room going, such as a bridge's to another network.
    Bots,
    /// Not members yet: they have not answered their invite.
    Invited,
    /// Not members: the people kept out, listed for who may let them back in.
    Banned,
}

impl MemberGroup {
    /// The group's heading.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Admins => tr!("Admins"),
            Self::Moderators => tr!("Moderators"),
            Self::Members => tr!("Members"),
            Self::Bots => tr!("Bots"),
            Self::Invited => tr!("Invited"),
            Self::Banned => tr!("Banned"),
        }
    }

    /// Whether it holds people who are in the room.
    #[must_use]
    pub const fn is_joined(self) -> bool {
        match self {
            Self::Admins | Self::Moderators | Self::Members => true,
            Self::Bots | Self::Invited | Self::Banned => false,
        }
    }
}

/// One member in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberRow {
    pub user: UserId,
    /// The name they use in this room, else their user id.
    pub name: Arc<str>,
    /// An `mxc://` URI.
    pub avatar: Option<Arc<str>>,
    /// The signed-in user.
    pub is_me: bool,
    /// Their presence; `None` until their server answers, when it will not say, for oneself,
    /// and past the first members the list asks about.
    pub presence: Option<Presence>,
}

impl MemberRow {
    /// The row's name as a list shows it, with "(you)" on oneself. A list draws the
    /// presence, when known, beside it ([`Presence::line`]).
    #[must_use]
    pub fn label(&self) -> String {
        if self.is_me {
            tr!("{name} (you)", name = self.name)
        } else {
            self.name.to_string()
        }
    }
}

/// One group of the list, with at least one member.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberGroupVm {
    pub group: MemberGroup,
    /// Who is here now first, then by name, ignoring case.
    pub members: Arc<[MemberRow]>,
}

/// The open member list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MembersVm {
    pub room: RoomId,
    /// In [`MemberGroup`] order; empty groups are left out.
    pub groups: Arc<[MemberGroupVm]>,
    /// How many people the groups hold together, without the bots, the invited and the banned.
    pub count: usize,
    /// The members have not been read yet.
    pub loading: bool,
    /// The members could not be read; the list shows what it had.
    pub failed: bool,
}

impl MembersVm {
    /// A list that knows only its room, as it is the moment it opens.
    #[must_use]
    pub fn opening(room: RoomId) -> Self {
        Self {
            room,
            groups: Arc::new([]),
            count: 0,
            loading: true,
            failed: false,
        }
    }
}

/// What the core offers for member lists.
pub trait MembersApi: Sized {
    /// The open list; `None` while no list is open.
    fn members(&self) -> &Observable<Option<MembersVm>>;

    /// Open `room`'s member list, replacing any open list. It shows at once; the future, when
    /// there is one, reads the members and must be run by the GUI.
    fn open_members(&self, session: &Session<SignedIn>, room: RoomId) -> Option<BoxFuture<()>>;

    /// Close the open list. Answers still on their way for it are dropped.
    fn close_members(&self);

    /// Ask again, after a minute or, while the server tells nothing, longer, for the open list's
    /// presences. `None` when no list is open
    /// or a refresh for it is already on its way; a GUI runs each future it gets and asks
    /// again once it ends, so the presences stay fresh while the list is open and nothing
    /// runs once it closes.
    fn members_presence_refresh(&self) -> Option<BoxFuture<()>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(is_me: bool, presence: Option<Presence>) -> MemberRow {
        MemberRow {
            user: UserId::new("@bob:example.org"),
            name: Arc::from("Bob"),
            avatar: None,
            is_me,
            presence,
        }
    }

    #[test]
    fn a_rows_label_is_its_name_and_you_on_oneself() {
        assert_eq!(row(false, None).label(), "Bob");
        assert_eq!(row(true, Some(Presence::Online)).label(), "Bob (you)");
    }
}
