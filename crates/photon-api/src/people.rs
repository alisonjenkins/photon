//! Finding people by name, to start a chat with them or invite them (spec 021 T042).
//!
//! A GUI hands every edit of its search field to [`PeopleApi::find_people`]. The core waits for
//! a pause in the typing, asks the homeserver's user directory, and publishes who it found. A
//! whole Matrix id typed in the field is always the first match, known to the server or not.

use std::sync::Arc;

use photon_text::tr;

use crate::UserId;
use crate::observable::Observable;
use crate::session::{BoxFuture, Session, SignedIn};

/// One person a search found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundPerson {
    pub user: UserId,
    /// Their display name, else their user id.
    pub name: Arc<str>,
    /// An `mxc://` URI.
    pub avatar: Option<Arc<str>>,
}

/// The people search as it stands.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PeopleVm {
    /// What is searched for, trimmed; empty when nothing is.
    pub query: Arc<str>,
    /// Who matches, best first. While searching, those of the last answer that still match.
    pub people: Arc<[FoundPerson]>,
    pub searching: bool,
    /// The homeserver could not be asked.
    pub failed: bool,
}

impl PeopleVm {
    /// The line under the search field, or `None` when the list speaks for itself.
    #[must_use]
    pub fn status(&self) -> Option<&'static str> {
        if self.query.is_empty() {
            None
        } else if self.searching {
            Some(tr!("Searching…"))
        } else if self.failed {
            Some(tr!("The search failed. You can still enter a whole user id, like @name:example.org."))
        } else if self.people.is_empty() {
            Some(tr!("Nobody found. You can enter a whole user id, like @name:example.org."))
        } else {
            None
        }
    }

    /// Whom Enter in the search field means: the whole user id typed there, or the only
    /// person found. `None` while that is not one person, so that nobody is written to by a
    /// guess.
    #[must_use]
    pub fn only_match(&self) -> Option<&UserId> {
        match &*self.people {
            [first, ..] if first.user.as_str() == &*self.query => Some(&first.user),
            [only] if !self.searching => Some(&only.user),
            _ => None,
        }
    }
}

/// What the core offers for finding people.
pub trait PeopleApi: Sized {
    /// The search and who it found.
    fn people(&self) -> &Observable<PeopleVm>;

    /// Search for `query`, replacing the search before it. The view-model takes the query at
    /// once; the future asks the homeserver and must be run by the GUI. `None` when there is
    /// nothing to ask: the query is blank, a whole user id, or the one already searched for.
    fn find_people(&self, session: &Session<SignedIn>, query: &str) -> Option<BoxFuture<()>>;

    /// Clear the search: the field it belongs to opened or closed.
    fn forget_people(&self);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(id: &str) -> FoundPerson {
        FoundPerson {
            user: UserId::new(id),
            name: Arc::from(id),
            avatar: None,
        }
    }

    fn found(query: &str, people: &[&str]) -> PeopleVm {
        PeopleVm {
            query: Arc::from(query),
            people: people.iter().map(|id| person(id)).collect(),
            ..PeopleVm::default()
        }
    }

    #[test]
    fn enter_means_the_typed_id_or_the_only_person_found() {
        let bob = UserId::new("@bob:example.org");
        assert_eq!(found("bob", &["@bob:example.org"]).only_match(), Some(&bob));
        assert_eq!(
            found(
                "@bob:example.org",
                &["@bob:example.org", "@bobby:example.org"]
            )
            .only_match(),
            Some(&bob)
        );
        assert_eq!(
            found("bob", &["@bob:example.org", "@bobby:example.org"]).only_match(),
            None
        );
        assert_eq!(found("bob", &[]).only_match(), None);
        let searching = PeopleVm {
            searching: true,
            ..found("bob", &["@bob:example.org"])
        };
        assert_eq!(searching.only_match(), None, "more may still be found");
    }

    #[test]
    fn the_status_says_what_the_list_does_not() {
        assert_eq!(PeopleVm::default().status(), None);
        assert_eq!(found("bob", &["@bob:example.org"]).status(), None);
        let says = |vm: PeopleVm, words: &str| {
            assert!(
                vm.status().is_some_and(|line| line.contains(words)),
                "{vm:?}"
            );
        };
        says(found("bob", &[]), "Nobody found");
        says(
            PeopleVm {
                searching: true,
                ..found("bob", &[])
            },
            "Searching",
        );
        says(
            PeopleVm {
                failed: true,
                ..found("bob", &[])
            },
            "failed",
        );
    }
}
