//! Friends: people kept in a list of their own, apart from rooms (backlog B109).
//!
//! Matrix has no friends, so the list is the account's own: every device follows it, and
//! nobody is told that they are on it.

use std::sync::Arc;

use crate::UserId;
use crate::observable::Observable;
use crate::profiles::Presence;
use crate::rooms::RoomsFailure;
use crate::session::{BoxFuture, Session, SignedIn};

/// A friend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Friend {
    pub user: UserId,
    /// Their name, or their user id until their server has given one.
    pub name: Arc<str>,
    /// An `mxc://` URI.
    pub avatar: Option<Arc<str>>,
    /// `None` until their server answers, or when it will not say.
    pub presence: Option<Presence>,
}

impl Friend {
    /// Whether they are around: online, away or not to be disturbed.
    #[must_use]
    pub const fn is_around(&self) -> bool {
        matches!(
            self.presence,
            Some(Presence::Online | Presence::Away | Presence::DoNotDisturb)
        )
    }
}

/// The account's friends.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FriendsVm {
    /// In the order of their names; `None` until the homeserver has said.
    pub people: Option<Arc<[Friend]>>,
    /// The list is open.
    pub open: bool,
    /// The person being added or taken off, while the homeserver is asked.
    pub changing: Option<UserId>,
    /// Why the last read or change did not work.
    pub failure: Option<RoomsFailure>,
}

impl FriendsVm {
    /// Whether `user` is a friend; `None` until the homeserver has said.
    #[must_use]
    pub fn has(&self, user: &UserId) -> Option<bool> {
        let people = self.people.as_ref()?;
        Some(people.iter().any(|friend| friend.user == *user))
    }

    /// The friends who are around, or with `around` false the others, in the order of their
    /// names.
    pub fn who(&self, around: bool) -> impl Iterator<Item = &Friend> {
        self.people
            .iter()
            .flat_map(|people| people.iter())
            .filter(move |friend| friend.is_around() == around)
    }
}

/// What the core offers for friends.
pub trait FriendsApi: Sized {
    /// The account's friends, as last read or changed.
    fn friends(&self) -> &Observable<FriendsVm>;

    /// Ask the homeserver who is a friend, for a surface that says so of one person; what is
    /// shown stays until the answer. The GUI must run the future.
    fn read_friends(&self, session: &Session<SignedIn>) -> BoxFuture<()>;

    /// Open the list. The future reads it, then each friend's name, picture and presence, and
    /// must be run by the GUI.
    fn open_friends(&self, session: &Session<SignedIn>) -> BoxFuture<()>;

    /// Close the list; nothing is asked about friends while it is closed.
    fn close_friends(&self);

    /// Ask again, after a minute or, while the server tells nothing, longer, for the friends'
    /// presences. `None` while the list is closed
    /// or a refresh is on its way; a GUI runs each future it gets and asks again once it ends.
    fn friends_refresh(&self) -> Option<BoxFuture<()>>;

    /// Make `user` a friend, or no longer one. `None` for the user themselves, and while
    /// another change is with the homeserver.
    fn set_friend(
        &self,
        session: &Session<SignedIn>,
        user: UserId,
        friend: bool,
    ) -> Option<BoxFuture<()>>;
}
