//! The people search, served through `PeopleApi` (spec 021 T042).
//!
//! Each search bumps a generation, so the answer to one that was replaced is dropped, and a
//! replaced search still waiting for a pause in the typing never asks the homeserver.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use photon_api::people::{FoundPerson, PeopleVm};
use photon_api::{Observable, UserId};
use photon_client::FoundUser;

use crate::client_port::ClientPortError;
use crate::request_ui_wake;
use crate::timeline::parse_user_id;

/// How long the typing pauses before the homeserver is asked.
const PAUSE: Duration = Duration::from_millis(250);

/// The most people one search asks for.
pub const LIMIT: u32 = 20;

/// The people search.
#[derive(Debug)]
pub struct PeopleShared {
    vm: Observable<PeopleVm>,
    state: Mutex<State>,
}

#[derive(Debug)]
struct State {
    generation: u64,
    vm: PeopleVm,
    pause: Duration,
    /// The people the account has direct chats with, the newest chat first; `None` until read
    /// for the search that is open.
    partners: Option<Arc<[FoundPerson]>>,
}

impl State {
    /// `found`, with the partners who match the search first. One who is in both is there once,
    /// in the partners' place.
    fn ranked(&self, found: Vec<FoundPerson>) -> Arc<[FoundPerson]> {
        let needle = self.vm.query.to_lowercase();
        let mut people: Vec<FoundPerson> = self
            .partners
            .iter()
            .flat_map(|partners| partners.iter())
            .filter(|person| matches(person, &needle))
            .cloned()
            .collect();
        let known: HashSet<UserId> = people.iter().map(|person| person.user.clone()).collect();
        people.extend(
            found
                .into_iter()
                .filter(|person| !known.contains(&person.user)),
        );
        people.into()
    }


    /// Take `vm` as the search, so answers to the one before it are dropped. Returns the new
    /// search's generation.
    fn replace(&mut self, vm: PeopleVm) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.vm = vm;
        self.generation
    }
}

impl PeopleShared {
    #[must_use]
    pub fn new() -> Self {
        Self {
            vm: Observable::new(PeopleVm::default(), request_ui_wake),
            state: Mutex::new(State {
                generation: 0,
                vm: PeopleVm::default(),
                pause: PAUSE,
                partners: None,
            }),
        }
    }

    pub const fn vm(&self) -> &Observable<PeopleVm> {
        &self.vm
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Take `query` as the search. Returns the generation to ask the homeserver for, or `None`
    /// when there is nothing to ask.
    pub fn search(&self, query: &str, own: &UserId) -> Option<u64> {
        let query = query.trim();
        let mut state = self.state();
        if *state.vm.query == *query {
            return None;
        }
        let vm = started(query, &state.vm.people, own);
        let asks = vm.searching;
        let generation = state.replace(vm);
        if asks {
            let kept = state.vm.people.to_vec();
            state.vm.people = state.ranked(kept);
        }
        let vm = state.vm.clone();
        drop(state);
        self.vm.publish(vm);
        asks.then_some(generation)
    }

    /// The query of search `generation`, unless a newer one replaced it.
    pub fn wanted(&self, generation: u64) -> Option<Arc<str>> {
        let state = self.state();
        (state.generation == generation).then(|| Arc::clone(&state.vm.query))
    }

    /// Whether the open search has yet to be told who the account chats with.
    pub fn wants_partners(&self) -> bool {
        self.state().partners.is_none()
    }

    /// The account has direct chats with `partners`, the newest first, as read for search
    /// `generation`. They are kept for the searches after it, until [`Self::forget`].
    pub fn partners_read(&self, generation: u64, partners: &[FoundUser], own: &UserId) {
        let mut state = self.state();
        if state.vm == PeopleVm::default() {
            // Closed while they were read.
            return;
        }
        let partners = partners
            .iter()
            .filter(|user| user.user_id != own.as_str())
            .map(person)
            .collect();
        state.partners = Some(partners);
        // One typed on since shows them with its own answer.
        if state.generation != generation {
            return;
        }
        let found = state.vm.people.to_vec();
        state.vm.people = state.ranked(found);
        let vm = state.vm.clone();
        drop(state);
        self.vm.publish(vm);
    }

    /// The homeserver's answer to search `generation`.
    pub fn answered(
        &self,
        generation: u64,
        answer: Result<Vec<FoundUser>, ClientPortError>,
        own: &UserId,
    ) {
        let mut state = self.state();
        if state.generation != generation {
            return;
        }
        state.vm.searching = false;
        match answer {
            Ok(found) => {
                let found = found
                    .iter()
                    .filter(|user| user.user_id != own.as_str())
                    .map(person)
                    .collect();
                state.vm.people = state.ranked(found);
            }
            Err(error) => {
                tracing::warn!(%error, "people search failed");
                state.vm.failed = true;
            }
        }
        let vm = state.vm.clone();
        drop(state);
        self.vm.publish(vm);
    }

    /// Clear the search and drop any answer on its way.
    pub fn forget(&self) {
        let mut state = self.state();
        if state.vm == PeopleVm::default() {
            return;
        }
        state.replace(PeopleVm::default());
        state.partners = None;
        drop(state);
        self.vm.publish(PeopleVm::default());
    }

    /// How long to wait for a pause in the typing.
    pub fn pause(&self) -> Duration {
        self.state().pause
    }

    /// Wait `pause` before each search from now on.
    pub fn set_pause(&self, pause: Duration) {
        self.state().pause = pause;
    }
}

/// A search for `query` as it starts, after one that found `people`. It is `searching` when the
/// homeserver is to be asked.
fn started(query: &str, people: &[FoundPerson], own: &UserId) -> PeopleVm {
    if query.is_empty() {
        return PeopleVm::default();
    }
    if let Some(user) = parse_user_id(query) {
        let whole = (user != *own).then(|| FoundPerson {
            name: Arc::from(user.as_str()),
            user,
            avatar: None,
        });
        return PeopleVm {
            query: Arc::from(query),
            people: whole.into_iter().collect(),
            ..PeopleVm::default()
        };
    }
    let needle = query.to_lowercase();
    PeopleVm {
        query: Arc::from(query),
        people: people
            .iter()
            .filter(|person| matches(person, &needle))
            .cloned()
            .collect(),
        searching: true,
        failed: false,
    }
}

fn person(user: &FoundUser) -> FoundPerson {
    let name = user
        .display_name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(&user.user_id);
    FoundPerson {
        name: Arc::from(name),
        avatar: user.avatar.as_deref().map(Arc::from),
        user: UserId::new(user.user_id.as_str()),
    }
}

/// Whether `needle`, in lower case, is in the person's name or id.
fn matches(person: &FoundPerson, needle: &str) -> bool {
    person.name.to_lowercase().contains(needle)
        || person.user.as_str().to_lowercase().contains(needle)
}

#[cfg(test)]
#[allow(clippy::panic, reason = "a test that panics is a failing test")]
mod tests {
    use super::*;

    fn me() -> UserId {
        UserId::new("@me:example.org")
    }

    fn user(user_id: &str, name: Option<&str>) -> FoundUser {
        FoundUser {
            user_id: user_id.to_owned(),
            display_name: name.map(ToOwned::to_owned),
            avatar: None,
        }
    }

    fn search(shared: &PeopleShared, query: &str) -> u64 {
        shared
            .search(query, &me())
            .unwrap_or_else(|| panic!("{query:?} asks nothing"))
    }

    fn names(shared: &PeopleShared) -> Vec<String> {
        let vm = shared.vm().snapshot();
        vm.people.iter().map(|p| p.name.to_string()).collect()
    }

    #[test]
    fn an_answer_lists_people_by_name_without_oneself() {
        let shared = PeopleShared::new();
        let generation = search(&shared, " b ");
        assert_eq!(&*shared.vm().snapshot().query, "b");
        assert!(shared.vm().snapshot().searching);
        shared.answered(
            generation,
            Ok(vec![
                user("@bob:example.org", Some(" Bob ")),
                user("@me:example.org", Some("Bea")),
                user("@bee:example.org", Some("  ")),
            ]),
            &me(),
        );
        assert_eq!(names(&shared), ["Bob", "@bee:example.org"]);
        assert!(!shared.vm().snapshot().searching);
    }

    #[test]
    fn typing_on_keeps_who_still_matches_until_the_answer() {
        let shared = PeopleShared::new();
        let generation = search(&shared, "b");
        shared.answered(
            generation,
            Ok(vec![
                user("@bob:example.org", Some("Robert")),
                user("@bea:example.org", Some("Bea")),
                user("@x:example.org", Some("BOBBY")),
            ]),
            &me(),
        );
        search(&shared, "bo");
        assert_eq!(names(&shared), ["Robert", "BOBBY"]);
    }

    #[test]
    fn people_the_account_chats_with_come_first_and_before_the_answer() {
        let shared = PeopleShared::new();
        let generation = search(&shared, "bo");
        assert!(shared.wants_partners());
        let partners = [
            user("@bob:example.org", Some("Bob")),
            user("@eve:example.org", Some("Eve")),
            user("@boris:other.org", Some("Boris")),
        ];
        shared.partners_read(generation, &partners, &me());
        assert_eq!(names(&shared), ["Bob", "Boris"]);
        assert!(shared.vm().snapshot().searching && !shared.wants_partners());

        shared.answered(
            generation,
            Ok(vec![
                user("@bobby:example.org", Some("Bobby")),
                user("@boris:other.org", Some("Boris")),
            ]),
            &me(),
        );
        assert_eq!(names(&shared), ["Bob", "Boris", "Bobby"]);

        search(&shared, "e");
        assert_eq!(names(&shared).first().map(String::as_str), Some("Bob"));
        search(&shared, "ev");
        assert_eq!(names(&shared), ["Eve"], "partners were not kept");

        shared.forget();
        assert!(shared.wants_partners());
        shared.partners_read(generation, &partners, &me());
        assert_eq!(*shared.vm().snapshot(), PeopleVm::default());
    }

    #[test]
    fn the_answer_to_a_replaced_or_cleared_search_is_dropped() {
        let shared = PeopleShared::new();
        let first = search(&shared, "b");
        let second = search(&shared, "bo");
        assert_eq!(shared.wanted(first), None);
        assert_eq!(shared.wanted(second).as_deref(), Some("bo"));
        shared.answered(first, Ok(vec![user("@b:example.org", None)]), &me());
        assert!(shared.vm().snapshot().searching);

        shared.forget();
        shared.answered(second, Ok(vec![user("@b:example.org", None)]), &me());
        assert_eq!(*shared.vm().snapshot(), PeopleVm::default());
    }

    #[test]
    fn a_whole_user_id_is_a_match_without_asking_and_ones_own_is_not() {
        let shared = PeopleShared::new();
        assert_eq!(shared.search("@new:elsewhere.org", &me()), None);
        assert_eq!(names(&shared), ["@new:elsewhere.org"]);
        assert!(!shared.vm().snapshot().searching);
        assert_eq!(shared.search("@me:example.org", &me()), None);
        assert!(names(&shared).is_empty());
    }

    #[test]
    fn the_same_query_or_a_blank_one_asks_nothing() {
        let shared = PeopleShared::new();
        let generation = search(&shared, "bob");
        assert_eq!(shared.search("bob ", &me()), None);
        assert!(
            shared.wanted(generation).is_some(),
            "the search was dropped"
        );
        assert_eq!(shared.search("  ", &me()), None);
        assert_eq!(*shared.vm().snapshot(), PeopleVm::default());
    }

    #[test]
    fn a_failed_search_says_so_until_the_next() {
        let shared = PeopleShared::new();
        let generation = search(&shared, "bob");
        shared.answered(generation, Err(ClientPortError::NotSignedIn), &me());
        let vm = shared.vm().snapshot();
        assert!(vm.failed && !vm.searching);
        search(&shared, "bobb");
        assert!(!shared.vm().snapshot().failed);
    }
}
