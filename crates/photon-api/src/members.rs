//! A room's member list (spec 018 US2, spec 015 US2).
//!
//! The list groups the room's joined members by role, as Discord does: admins, then
//! moderators, then everyone else, each group sorted by name. Clicking a member opens their
//! profile card through [`ProfilesApi`](crate::profiles::ProfilesApi). One list is open at a
//! time.

use std::sync::Arc;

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
}

impl MemberGroup {
    /// The group's heading.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Admins => "Admins",
            Self::Moderators => "Moderators",
            Self::Members => "Members",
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
}

/// One group of the list, with at least one member.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberGroupVm {
    pub group: MemberGroup,
    /// Sorted by name, ignoring case.
    pub members: Arc<[MemberRow]>,
}

/// The open member list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MembersVm {
    pub room: RoomId,
    /// In [`MemberGroup`] order; empty groups are left out.
    pub groups: Arc<[MemberGroupVm]>,
    /// How many members the groups hold together.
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
}
