//! The account's friends, served through `FriendsApi` (backlog B109).
//!
//! Each change and each sign-out bumps a generation, so a read that a change overtook, which may
//! answer with the older list, is dropped, and so is an answer for an account signed out. Names,
//! pictures and presences are asked for only while the list is open; what is known of a friend
//! stays when the list is read again.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use photon_api::friends::{Friend, FriendsVm};
use photon_api::rooms::RoomsFailure;
use photon_api::{Observable, UserId};

use crate::presence_asks::{Answer, Pace};
use crate::profiles::{PRESENCE_REFRESH, presence_of};
use crate::request_ui_wake;

/// How many friends, from the top of the list, are asked about. Each is two requests, the
/// second again every minute.
const ASKED: usize = 100;

/// What a friend's profile says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    pub name: Option<String>,
    pub avatar: Option<String>,
}

/// The friends.
#[derive(Debug)]
pub struct FriendsShared {
    vm: Observable<FriendsVm>,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    generation: u64,
    vm: FriendsVm,
    /// A presence refresh is on its way.
    refreshing: bool,
    /// How long one waits; a minute unless a test says otherwise.
    refresh_every: Option<Duration>,
    pace: Pace,
}

impl FriendsShared {
    #[must_use]
    pub fn new() -> Self {
        Self {
            vm: Observable::new(FriendsVm::default(), request_ui_wake),
            state: Mutex::new(State::default()),
        }
    }

    pub const fn vm(&self) -> &Observable<FriendsVm> {
        &self.vm
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Change the state with `change` and publish it, unless `change` says `None`.
    fn change<T>(&self, change: impl FnOnce(&mut State) -> Option<T>) -> Option<T> {
        let mut state = self.state();
        let changed = change(&mut state)?;
        let shown = state.vm.clone();
        drop(state);
        self.vm.publish(shown);
        Some(changed)
    }

    /// Open the list, or close it.
    pub fn set_open(&self, open: bool) {
        self.change(|state| {
            (state.vm.open != open).then(|| {
                state.vm.open = open;
                state.vm.failure = None;
            })
        });
    }

    /// The generation a read started now belongs to.
    pub fn reading(&self) -> u64 {
        self.state().generation
    }

    /// Start adding `user` or taking them off. `None` while another change is going.
    pub fn changing(&self, user: UserId) -> Option<u64> {
        self.change(|state| {
            if state.vm.changing.is_some() {
                return None;
            }
            state.generation = state.generation.wrapping_add(1);
            state.vm.changing = Some(user);
            state.vm.failure = None;
            Some(state.generation)
        })
    }

    /// A read of `generation` ended.
    pub fn read(&self, generation: u64, answer: Result<Vec<String>, RoomsFailure>) {
        self.change(|state| {
            // A change going has the newer answer.
            (state.generation == generation && state.vm.changing.is_none())
                .then(|| state.take(answer))
        });
    }

    /// The change of `generation` ended, with the friends then.
    pub fn changed(&self, generation: u64, answer: Result<Vec<String>, RoomsFailure>) {
        self.change(|state| {
            (state.generation == generation).then(|| {
                state.vm.changing = None;
                // A read begun before the change ended may still answer with the older list.
                state.generation = state.generation.wrapping_add(1);
                state.take(answer);
            })
        });
    }

    /// Who to ask about, the first [`ASKED`] of the open list; nobody while it is closed.
    pub fn to_ask(&self) -> Vec<UserId> {
        let people = {
            let state = self.state();
            state.vm.people.clone().filter(|_| state.vm.open)
        };
        let people = people.iter().flat_map(|people| people.iter());
        people.take(ASKED).map(|friend| friend.user.clone()).collect()
    }

    /// The names and pictures asked for arrived; one that could not be read changes nothing.
    pub fn named(&self, answers: Vec<(UserId, Option<Named>)>) {
        self.update(answers, |friend, named| {
            let Some(named) = named else {
                return;
            };
            friend.name = named
                .name
                .map_or_else(|| Arc::from(friend.user.as_str()), Arc::from);
            friend.avatar = named.avatar.map(Arc::from);
        });
    }

    /// The presences asked for arrived; one that could not be read shows none.
    pub fn seen(&self, answers: Vec<Answer>) {
        self.state().pace.heard(&answers);
        let answers = answers
            .into_iter()
            .map(|(user, answer)| (user, answer.ok().and_then(presence_of)))
            .collect();
        self.update(answers, |friend, presence| friend.presence = presence);
    }

    /// Have `put` write each answer to its friend, and publish if that changed anything.
    fn update<T>(&self, answers: Vec<(UserId, T)>, put: impl Fn(&mut Friend, T)) {
        self.change(|state| {
            let before = state.vm.people.as_ref()?;
            let mut people = before.to_vec();
            for (user, answer) in answers {
                if let Some(friend) = people.iter_mut().find(|friend| friend.user == user) {
                    put(friend, answer);
                }
            }
            sort(&mut people);
            (people[..] != before[..]).then(|| state.vm.people = Some(people.into()))
        });
    }

    /// Start a presence refresh, unless the list is closed or one is on its way.
    pub fn start_refresh(self: &Arc<Self>) -> Option<RefreshEnds> {
        let mut state = self.state();
        if !state.vm.open || state.refreshing {
            return None;
        }
        state.refreshing = true;
        drop(state);
        Some(RefreshEnds(Arc::clone(self)))
    }

    /// How long a presence refresh waits before it asks.
    pub fn refresh_every(&self) -> Duration {
        let state = self.state();
        let every = state.refresh_every.unwrap_or(PRESENCE_REFRESH);
        state.pace.wait(every)
    }

    /// Wait `every` before each presence refresh from now on.
    pub fn set_refresh_every(&self, every: Duration) {
        self.state().refresh_every = Some(every);
    }

    /// The account signed out.
    pub fn clear(&self) {
        self.change(|state| {
            state.generation = state.generation.wrapping_add(1);
            state.vm = FriendsVm::default();
            state.pace = Pace::default();
            Some(())
        });
    }
}

impl State {
    fn take(&mut self, answer: Result<Vec<String>, RoomsFailure>) {
        match answer {
            Ok(ids) => {
                let known = self.vm.people.take();
                let friend = |id: String| {
                    let user = UserId::new(id);
                    let known = known.iter().flat_map(|people| people.iter());
                    known
                        .clone()
                        .find(|friend| friend.user == user)
                        .cloned()
                        .unwrap_or_else(|| Friend {
                            name: Arc::from(user.as_str()),
                            user,
                            avatar: None,
                            presence: None,
                        })
                };
                let mut people: Vec<Friend> = ids.into_iter().map(friend).collect();
                sort(&mut people);
                self.vm.people = Some(people.into());
                self.vm.failure = None;
            }
            Err(failure) => self.vm.failure = Some(failure),
        }
    }
}

/// By name, whatever its capitals, then by id.
fn sort(people: &mut [Friend]) {
    people.sort_by_cached_key(|friend| (friend.name.to_lowercase(), friend.user.to_string()));
}

/// Ends the presence refresh when dropped, so one dropped before it ends does not stop the next
/// from starting.
#[derive(Debug)]
pub struct RefreshEnds(Arc<FriendsShared>);

impl Drop for RefreshEnds {
    fn drop(&mut self) {
        self.0.state().refreshing = false;
    }
}

#[cfg(test)]
mod tests {
    use photon_client::SeenPresence;

    use super::*;
    use crate::client_port::ClientPortError;

    const BOB: &str = "@bob:example.org";
    const EVE: &str = "@eve:example.org";

    fn names(shared: &FriendsShared) -> Vec<String> {
        let people = shared.vm().snapshot().people.clone();
        let people = people.iter().flat_map(|people| people.iter());
        people.map(|friend| friend.name.to_string()).collect()
    }

    fn named(user: &str, name: &str) -> (UserId, Option<Named>) {
        let named = Named {
            name: Some(name.to_owned()),
            avatar: None,
        };
        (UserId::new(user), Some(named))
    }

    #[test]
    fn a_read_overtaken_by_a_change_is_dropped() {
        let shared = FriendsShared::new();
        let before = shared.reading();
        let change = shared.changing(UserId::new(EVE));
        shared.read(before, Ok(Vec::new()));
        assert_eq!(shared.vm().snapshot().people, None);
        shared.changed(change.unwrap_or_default(), Ok(vec![EVE.to_owned()]));
        shared.read(before, Ok(Vec::new()));
        assert_eq!(names(&shared), [EVE]);
    }

    #[test]
    fn the_list_is_in_the_order_of_names_and_keeps_what_it_knows() {
        let shared = FriendsShared::new();
        shared.read(0, Ok(vec![BOB.to_owned(), EVE.to_owned()]));
        shared.named(vec![named(BOB, "robert"), named(EVE, "Evelyn")]);
        assert_eq!(names(&shared), ["Evelyn", "robert"]);
        shared.seen(vec![(UserId::new(BOB), Ok(SeenPresence::Unavailable))]);
        shared.read(0, Ok(vec![BOB.to_owned()]));
        assert_eq!(names(&shared), ["robert"]);
        assert_eq!(shared.vm().snapshot().who(true).count(), 1);
        shared.named(vec![(UserId::new(BOB), None)]);
        assert_eq!(names(&shared), ["robert"], "a failed read changes nothing");
    }

    #[test]
    fn nobody_is_asked_about_while_the_list_is_closed() {
        let shared = Arc::new(FriendsShared::new());
        shared.read(0, Ok(vec![BOB.to_owned()]));
        assert!(shared.to_ask().is_empty());
        assert!(shared.start_refresh().is_none());
        shared.set_open(true);
        assert_eq!(shared.to_ask(), [UserId::new(BOB)]);
        let refresh = shared.start_refresh();
        assert!(refresh.is_some());
        assert!(shared.start_refresh().is_none(), "two at once");
        drop(refresh);
        assert!(shared.start_refresh().is_some());
    }

    #[test]
    fn an_answer_that_changes_nothing_is_not_published() {
        let shared = FriendsShared::new();
        shared.read(0, Ok(vec![BOB.to_owned()]));
        let version = shared.vm().version();
        shared.seen(vec![(UserId::new(BOB), Err(ClientPortError::NotSignedIn))]);
        assert_eq!(shared.vm().version(), version);
    }

    #[test]
    fn signing_out_forgets_the_friends_and_drops_a_late_answer() {
        let shared = FriendsShared::new();
        let read = shared.reading();
        shared.set_open(true);
        shared.clear();
        shared.read(read, Ok(vec![EVE.to_owned()]));
        assert_eq!(shared.vm().snapshot(), FriendsVm::default().into());
    }
}
