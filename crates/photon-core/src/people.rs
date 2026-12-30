//! The people search, served through `PeopleApi` (spec 021 T042).
//!
//! Each search bumps a generation, so the answer to one that was replaced is dropped, and a
//! replaced search still waiting for a pause in the typing never asks the homeserver.

use std::collections::{HashMap, HashSet};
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
    /// Counts the times the search was cleared, so nobody read for one that is over is kept.
    opened: u64,
    /// The people this device knows, best first, are read or being read for the search that is
    /// open.
    asked_known: bool,
    known: Vec<FoundPerson>,
}

impl State {
    /// `found`, with the known people who match the search best before them, at most [`LIMIT`].
    /// One who is in both is there once, in the known people's place.
    fn ranked(&self, found: Vec<FoundPerson>) -> Arc<[FoundPerson]> {
        let needle = self.vm.query.to_lowercase();
        let mut people: Vec<(Rank, &FoundPerson)> = self
            .known
            .iter()
            .filter_map(|person| Some((rank(person, &needle)?, person)))
            .collect();
        // Stable, so equal matches stay best known first.
        people.sort_by_key(|(rank, _)| *rank);
        people.truncate(usize::try_from(LIMIT).unwrap_or(usize::MAX));
        let mut people: Vec<FoundPerson> =
            people.into_iter().map(|(_, person)| person.clone()).collect();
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
                opened: 0,
                asked_known: false,
                known: Vec::new(),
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

    /// Start reading the people this device knows, once for each opened search: what to hand to
    /// [`Self::known_read`]. `None` when they are read or being read.
    pub fn read_known(&self) -> Option<u64> {
        let mut state = self.state();
        if state.asked_known {
            return None;
        }
        state.asked_known = true;
        Some(state.opened)
    }

    /// This device knows `people`, best first, after those it said before. They are kept for
    /// the searches after this one, until [`Self::forget`].
    pub fn known_read(&self, opened: u64, people: &[FoundUser], own: &UserId) {
        let mut state = self.state();
        if state.opened != opened {
            // Closed while they were read.
            return;
        }
        let mut places: HashMap<UserId, usize> = (0..)
            .zip(&state.known)
            .map(|(place, known)| (known.user.clone(), place))
            .collect();
        for user in people.iter().filter(|user| user.user_id != own.as_str()) {
            let person = person(user);
            let place = *places
                .entry(person.user.clone())
                .or_insert(state.known.len());
            match state.known.get_mut(place) {
                Some(known) => *known = person,
                None => state.known.push(person),
            }
        }
        if state.vm.query.is_empty() {
            return;
        }
        let found = state.vm.people.to_vec();
        state.vm.people = state.ranked(found);
        let vm = state.vm.clone();
        drop(state);
        self.vm.publish(vm);
    }

    /// Those of `users` whom this device does not know, as far as the search was told.
    pub fn unknown(&self, users: Vec<String>) -> Vec<String> {
        let known = self.state().known.clone();
        let known: HashSet<&str> = known.iter().map(|person| person.user.as_str()).collect();
        users
            .into_iter()
            .filter(|user| !known.contains(user.as_str()))
            .collect()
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
        state.opened = state.opened.wrapping_add(1);
        state.asked_known = false;
        state.known.clear();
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
            .filter(|person| rank(person, &needle).is_some())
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

/// How well a person matches, best first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    /// Their name or username starts with what was typed.
    Start,
    /// Every word typed starts a word of their name.
    WordStarts,
    /// It is somewhere in their name or username.
    Inside,
}

/// How well `needle`, in lower case, matches the person's name or id, or `None` when it does
/// not. The homeserver in the id counts only for a needle that looks like an id: everybody of
/// one homeserver has it.
fn rank(person: &FoundPerson, needle: &str) -> Option<Rank> {
    let name = person.name.to_lowercase();
    let id = person.user.as_str().to_lowercase();
    let username = id.split(':').next().unwrap_or_default();
    // A person without a name goes by their id.
    let name = if name == id { username } else { name.as_str() };
    let starts = |typed: &str| {
        name.split(|c: char| !c.is_alphanumeric())
            .any(|word| word.starts_with(typed))
    };
    if name.starts_with(needle) || username.trim_start_matches('@').starts_with(needle) {
        Some(Rank::Start)
    } else if needle.split_whitespace().all(starts) {
        Some(Rank::WordStarts)
    } else if name.contains(needle)
        || username.contains(needle)
        || (needle.contains(':') && id.contains(needle))
    {
        Some(Rank::Inside)
    } else {
        None
    }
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

    /// The search opened, and what reads the people this device knows.
    fn reading(shared: &PeopleShared) -> u64 {
        shared
            .read_known()
            .unwrap_or_else(|| panic!("they were read before"))
    }

    #[test]
    fn people_this_device_knows_come_first_and_before_the_answer() {
        let shared = PeopleShared::new();
        let generation = search(&shared, "bo");
        let opened = reading(&shared);
        assert_eq!(shared.read_known(), None, "read twice");
        let known = [
            user("@bob:example.org", Some("Bob")),
            user("@eve:example.org", Some("Eve")),
            user("@boris:other.org", Some("Boris")),
            user("@me:example.org", Some("Bo")),
        ];
        shared.known_read(opened, &known, &me());
        assert_eq!(names(&shared), ["Bob", "Boris"]);
        assert!(shared.vm().snapshot().searching);

        shared.answered(
            generation,
            Ok(vec![
                user("@bobby:example.org", Some("Bobby")),
                user("@boris:other.org", Some("Boris")),
            ]),
            &me(),
        );
        assert_eq!(names(&shared), ["Bob", "Boris", "Bobby"]);

        search(&shared, "ev");
        assert_eq!(names(&shared), ["Eve"], "they were not kept");

        shared.forget();
        shared.known_read(opened, &known, &me());
        assert_eq!(*shared.vm().snapshot(), PeopleVm::default());
        search(&shared, "bo");
        assert!(names(&shared).is_empty(), "kept from the search before");
        assert_ne!(reading(&shared), opened);
    }

    #[test]
    fn someone_known_later_shows_after_the_answer_and_a_name_replaces_an_id() {
        let shared = PeopleShared::new();
        let generation = search(&shared, "bo");
        let opened = reading(&shared);
        shared.known_read(opened, &[user("@bob:example.org", None)], &me());
        shared.answered(generation, Ok(Vec::new()), &me());
        assert_eq!(names(&shared), ["@bob:example.org"]);
        let friends = vec!["@bob:example.org".to_owned(), "@boris:x.org".to_owned()];
        assert_eq!(shared.unknown(friends), ["@boris:x.org"]);
        let later = [
            user("@boris:x.org", Some("Boris")),
            user("@bob:example.org", Some("Bob")),
        ];
        shared.known_read(opened, &later, &me());
        assert_eq!(names(&shared), ["Bob", "Boris"]);
    }

    #[test]
    fn a_better_match_comes_first_and_the_homeserver_is_no_match() {
        let shared = PeopleShared::new();
        search(&shared, "ex");
        let known = [
            user("@a:example.org", Some("Flex")),
            user("@b:example.org", Some("xXexXx")),
            user("@c:example.org", Some("Old (ex) Boss")),
            user("@exa:example.org", Some("Zed")),
            user("@d:example.org", None),
            user("@e:example.org", Some("Eve")),
        ];
        shared.known_read(reading(&shared), &known, &me());
        assert_eq!(names(&shared), ["Zed", "Old (ex) Boss", "Flex", "xXexXx"]);
        search(&shared, "e:ex");
        assert_eq!(names(&shared), ["Eve"]);
    }

    #[test]
    fn a_long_list_of_known_people_is_cut_short() {
        let shared = PeopleShared::new();
        search(&shared, "bo");
        let known: Vec<FoundUser> = (0..100)
            .map(|n| user(&format!("@bo{n}:example.org"), None))
            .collect();
        shared.known_read(reading(&shared), &known, &me());
        assert_eq!(names(&shared).len(), usize::try_from(LIMIT).unwrap_or(0));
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
