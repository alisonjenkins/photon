//! Groups of a room's people that can be mentioned together, such as `@Raiders` (spec 021
//! B111).
//!
//! They are the room's own setting, so everyone in it sees the same ones. A mention of a group
//! notifies each person in it, in every Matrix client.

use photon_text::tr;
use std::sync::Arc;

use crate::RoomId;
use crate::UserId;
use crate::observable::Observable;
use crate::rooms::RoomsFailure;
use crate::session::BoxFuture;
use crate::session::Session;
use crate::session::SignedIn;

/// The longest name of a group, in characters.
pub const GROUP_NAME_CHARS: usize = 32;

/// The groups one person is in, in one room.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupsVm {
    pub room: RoomId,
    pub user: UserId,
    /// The groups they are in, by name.
    pub within: Arc<[Arc<str>]>,
    /// The room's other groups, by name.
    pub others: Arc<[Arc<str>]>,
    /// This user may put people in groups and take them out.
    pub may_change: bool,
    /// A change is with the homeserver.
    pub busy: bool,
    /// Why the last change was not made.
    pub failure: Option<GroupsFailure>,
}

/// Why someone was not put in a group, or taken out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GroupsFailure {
    /// Blank, too long, or what `@room` is written as.
    Name,
    Server(RoomsFailure),
}

impl std::fmt::Display for GroupsFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Name => f.write_str(&tr!(
                "Give the group a name of up to {most} characters, other than \"room\".",
                most = GROUP_NAME_CHARS
            )),
            Self::Server(failure) => failure.fmt(f),
        }
    }
}

/// What the core offers a GUI for the groups of the person on the open profile card.
pub trait GroupsApi {
    /// The person's groups; `None` while no card asks, or until they are read.
    fn groups(&self) -> &Observable<Option<GroupsVm>>;

    /// Ask for `user`'s groups in `room`. The future ends once [`Self::groups`] has them, or
    /// the homeserver did not say.
    fn open_groups(
        &self,
        session: &Session<SignedIn>,
        room: RoomId,
        user: UserId,
    ) -> BoxFuture<()>;

    /// Put the person in the group `name`, or take them out. A name the room does not have
    /// starts a group; a group nobody is left in is gone. `None` when nothing is asked: nobody
    /// is shown, a change is under way, or the name will not do, which [`GroupsVm::failure`]
    /// then says.
    fn set_in_group(
        &self,
        session: &Session<SignedIn>,
        name: &str,
        within: bool,
    ) -> Option<BoxFuture<()>>;

    /// Show nobody's groups.
    fn close_groups(&self);
}
