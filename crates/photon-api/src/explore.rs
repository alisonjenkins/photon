//! Browsing rooms the account is not in: the homeserver's public rooms, searched by name, and
//! the rooms of a space.
//!
//! The card lists a page at a time. Picking a room goes on to the join card
//! ([`crate::join::JoinApi::look_up_room`]) by the row's address, so a room is always shown
//! before it is joined.

use std::sync::Arc;

use crate::session::{BoxFuture, Session, SignedIn};
use crate::{Observable, RoomId};

/// A room in the list.
#[derive(Clone, PartialEq, Eq)]
pub struct ListedRoom {
    pub room: RoomId,
    /// Its name, else its address.
    pub name: Arc<str>,
    pub topic: Option<Arc<str>>,
    /// An `mxc://` URI.
    pub avatar: Option<Arc<str>>,
    /// How many people have joined.
    pub people: u64,
    /// What to look the room up by.
    pub address: Arc<str>,
    /// This account is already in it.
    pub joined: bool,
}

impl ListedRoom {
    /// How many people are in the room, in words.
    #[must_use]
    pub fn people_line(&self) -> String {
        match self.people {
            1 => "1 person".to_owned(),
            people => format!("{people} people"),
        }
    }
}

// Names and topics stay out of logs, which only need to say which room.
impl std::fmt::Debug for ListedRoom {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ListedRoom")
            .field("room", &self.room)
            .field("joined", &self.joined)
            .finish_non_exhaustive()
    }
}

/// How joining every room listed goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JoinRun {
    /// How many rooms have been tried.
    pub done: usize,
    pub of: usize,
}

/// The open list of rooms to explore.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExploreVm {
    /// The space whose rooms these are, by name; `None` for the public rooms. A space's list
    /// leaves out the rooms this account is in.
    pub space: Option<Arc<str>>,
    /// The rooms found so far, in the server's order.
    pub rooms: Arc<[ListedRoom]>,
    /// A page is on its way.
    pub loading: bool,
    /// The server has more rooms than are listed.
    pub more: bool,
    /// The last page asked for did not arrive.
    pub failed: bool,
    /// Every room listed is being joined, one after another.
    pub joining: Option<JoinRun>,
    /// How many rooms did not let this account in when it last joined them all.
    pub refused: usize,
}

impl ExploreVm {
    /// How many rooms [`ExploreApi::join_listed`] would join now; 0 when it is not to be
    /// offered. Public rooms are too many, and too unlike, to join at once.
    #[must_use]
    pub fn joinable(&self) -> usize {
        if self.space.is_none() || self.joining.is_some() {
            return 0;
        }
        self.rooms.iter().filter(|room| !room.joined).count()
    }

    /// How joining every room goes or went, in words, when there is something to say.
    #[must_use]
    pub fn join_line(&self) -> Option<String> {
        if let Some(run) = self.joining {
            let now = run.done.saturating_add(1).min(run.of);
            return Some(format!("Joining {now} of {}…", run.of));
        }
        match self.refused {
            0 => None,
            1 => Some("One room could not be joined. It may need an invite.".to_owned()),
            some => Some(format!(
                "{some} rooms could not be joined. They may need an invite."
            )),
        }
    }

    /// The line to show under the rooms, when there is something to say.
    #[must_use]
    pub fn status(&self) -> Option<&'static str> {
        if self.loading {
            Some("Loading rooms…")
        } else if self.failed {
            Some("The rooms could not be loaded.")
        } else if !self.rooms.is_empty() {
            None
        } else if self.more {
            Some("You are in all of the rooms so far.")
        } else if self.space.is_some() {
            Some("There are no other rooms in this space.")
        } else {
            Some("No public rooms were found.")
        }
    }
}

/// Browsing the homeserver's public rooms.
pub trait ExploreApi: Sized {
    /// The open list; `None` while it is closed.
    fn exploring(&self) -> &Observable<Option<ExploreVm>>;

    /// List the public rooms whose name, topic or address has `query` in it, or all of them
    /// when it is blank, opening the list if it is closed and replacing what it shows. The GUI
    /// runs the future; the rooms are in [`Self::exploring`].
    fn browse_rooms(&self, session: &Session<SignedIn>, query: &str) -> BoxFuture<()>;

    /// List the rooms of the space `space` that this account is not in, opening the list if it
    /// is closed and replacing what it shows. `None` when `space` is not one this account is in.
    fn explore_space(&self, session: &Session<SignedIn>, space: RoomId) -> Option<BoxFuture<()>>;

    /// Load the next page, or the one that failed again. `None` when there is none or one is
    /// already on its way.
    fn more_rooms(&self, session: &Session<SignedIn>) -> Option<BoxFuture<()>>;

    /// Join every room listed that this account is not in, one after another. Each leaves the
    /// list as it is joined; those that do not let the account in stay, and
    /// [`ExploreVm::refused`] counts them. Closing the list, or listing something else, stops
    /// after the room being joined. `None` when [`ExploreVm::joinable`] is 0.
    fn join_listed(&self, session: &Session<SignedIn>) -> Option<BoxFuture<()>>;

    /// Close the list. A page still on its way is dropped.
    fn close_explore(&self);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_list_says_whether_it_is_loading_failed_or_has_nothing() {
        let loading = ExploreVm {
            loading: true,
            ..ExploreVm::default()
        };
        let failed = ExploreVm {
            failed: true,
            ..ExploreVm::default()
        };
        let lines = [&loading, &failed, &ExploreVm::default()].map(ExploreVm::status);
        assert!(lines.iter().all(Option::is_some));
        assert!(lines[0] != lines[1] && lines[1] != lines[2] && lines[0] != lines[2]);
    }

    #[test]
    fn joining_every_room_says_how_far_it_is_and_how_many_refused() {
        let run = |done| ExploreVm {
            joining: Some(JoinRun { done, of: 3 }),
            ..ExploreVm::default()
        };
        assert_eq!(run(0).join_line().as_deref(), Some("Joining 1 of 3…"));
        assert_eq!(run(3).join_line().as_deref(), Some("Joining 3 of 3…"));
        assert_eq!(ExploreVm::default().join_line(), None);
        let refused = |refused| ExploreVm {
            refused,
            ..ExploreVm::default()
        };
        assert!(refused(1).join_line().is_some_and(|line| line.starts_with("One room")));
        assert!(refused(2).join_line().is_some_and(|line| line.starts_with("2 rooms")));
    }

    #[test]
    fn a_listed_rooms_name_and_topic_stay_out_of_logs() {
        let room = ListedRoom {
            room: RoomId::new("!r:example.org"),
            name: Arc::from("secret name"),
            topic: Some(Arc::from("secret topic")),
            avatar: None,
            people: 1,
            address: Arc::from("#secret:example.org"),
            joined: false,
        };
        assert!(!format!("{room:?}").contains("secret"));
        assert_eq!(room.people_line(), "1 person");
    }
}
