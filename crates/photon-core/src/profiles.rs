//! The open profile card, served through `ProfilesApi` (spec 018).
//!
//! Opening a card publishes it at once from whatever [`ProfileBook`] holds, then the
//! person's profile and the rooms in common arrive and fill it in. Each open bumps a
//! generation, so an answer meant for a card that was closed or replaced is dropped rather
//! than drawn over the card now open.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use photon_client::SeenPresence;
use photon_api::profiles::GameAccount;
use photon_api::profiles::MeVm;
use photon_api::profiles::{MutualRoom, Presence, ProfileCardVm, StatusVm};
use photon_api::rooms::{RoomKind, RoomRow};
use photon_api::{Observable, RoomId, UserId};
use serde_json::{Map, Value};
use web_time::Instant;

use crate::client_port::ClientPortError;
use crate::online_waits::{Wait, Waits};
use crate::profile::{Profile, card_names};
use crate::profile_book::ProfileBook;
use crate::request_ui_wake;
use crate::settings::sections::time::TimePrefs;

/// An open card asks for its person's presence again this often (spec 018 FR-007).
pub const PRESENCE_REFRESH: std::time::Duration = std::time::Duration::from_mins(1);

/// The open card and the profiles held for it.
#[derive(Debug)]
pub struct ProfilesShared {
    vm: Observable<Option<ProfileCardVm>>,
    me: Observable<MeVm>,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    book: ProfileBook,
    open: Option<Open>,
    generation: u64,
    /// The card a presence refresh is on its way for.
    refreshing: Option<u64>,
    /// How long a refresh waits before it asks; a minute unless a test shortens it.
    refresh_every: Option<std::time::Duration>,
    /// Milliseconds since the Unix epoch; the system clock unless a test sets one.
    wall_clock: Option<fn() -> u64>,
    /// How the card tells the time.
    time: TimePrefs,
    /// Who the user waits for to come online.
    waits: Waits,
}

impl State {
    fn now_ms(&self) -> u64 {
        self.wall_clock
            .map_or_else(crate::runtime::unix_now_ms, |clock| clock())
    }
}

#[derive(Debug)]
struct Open {
    generation: u64,
    user: UserId,
    room: Option<RoomId>,
    is_me: bool,
    mutual: Arc<[MutualRoom]>,
    /// The one-to-one chat with them, if there is one.
    chat: Option<RoomId>,
    /// Answers still to come: the profile, the rooms in common, or both.
    waiting_profile: bool,
    waiting_mutual: bool,
    presence: Option<Presence>,
    /// The name they go by in `room`, when the card was opened from one and they set one.
    room_name: Option<String>,
}

/// What [`ProfilesShared::open`] wants fetched for the card it opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fetch {
    pub generation: u64,
    /// Ask the person's server for their profile too; otherwise the one held is fresh.
    pub profile: bool,
}

impl Default for ProfilesShared {
    fn default() -> Self {
        Self::new()
    }
}

impl ProfilesShared {
    #[must_use]
    pub fn new() -> Self {
        Self {
            vm: Observable::new(None, request_ui_wake),
            me: Observable::new(MeVm::default(), request_ui_wake),
            state: Mutex::new(State::default()),
        }
    }

    pub const fn vm(&self) -> &Observable<Option<ProfileCardVm>> {
        &self.vm
    }

    pub const fn me(&self) -> &Observable<MeVm> {
        &self.me
    }

    /// `user` signed in: until their profile is read, they go by the first part of their id.
    pub fn signed_in(&self, user: &UserId) {
        self.me.publish(MeVm {
            user: Some(user.clone()),
            name: local_part(user),
            avatar: None,
        });
    }

    /// Nobody is signed in any more.
    pub fn signed_out(&self) {
        self.me.publish(MeVm::default());
    }

    /// `user`'s profile was read outside a card.
    pub fn read(&self, user: &UserId, answer: Result<Map<String, Value>, ClientPortError>, now: Instant) {
        // No card has this generation, so an open one stays as it is.
        self.profile_arrived(0, user, answer, now);
    }

    /// Show `profile` as the signed-in user's own, if `user` is them.
    fn show_me(&self, user: &UserId, profile: &Profile) {
        if self.me.snapshot().user.as_ref() != Some(user) {
            return;
        }
        let name = profile.display_name.as_deref().map(str::trim);
        let me = MeVm {
            user: Some(user.clone()),
            name: name
                .filter(|name| !name.is_empty())
                .map_or_else(|| local_part(user), Arc::from),
            avatar: profile.avatar.as_deref().map(Arc::from),
        };
        if *self.me.snapshot() != me {
            self.me.publish(me);
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Tell times as `prefs` say from the next card on.
    pub fn use_time(&self, prefs: &TimePrefs) {
        self.state().time = prefs.clone();
    }

    /// Open `user`'s card, replacing any open card, and publish it from what is held.
    pub fn open(&self, user: UserId, room: Option<RoomId>, own: &UserId, now: Instant) -> Fetch {
        let mut state = self.state();
        state.generation = state.generation.wrapping_add(1);
        let generation = state.generation;
        let want = state.book.want(user.as_str(), now);
        state.open = Some(Open {
            generation,
            is_me: &user == own,
            user,
            room,
            mutual: Arc::new([]),
            chat: None,
            waiting_profile: want.fetch,
            waiting_mutual: true,
            presence: None,
            room_name: None,
        });
        let card = card_of(&state);
        drop(state);
        self.vm.publish(card);
        Fetch {
            generation,
            profile: want.fetch,
        }
    }

    /// `user`'s profile arrived, or the request was refused. Held either way; the card is
    /// redrawn only if it is still theirs.
    pub fn profile_arrived(
        &self,
        generation: u64,
        user: &UserId,
        answer: Result<Map<String, Value>, ClientPortError>,
        now: Instant,
    ) {
        let profile = match answer {
            Ok(fields) => Some(Profile::from_fields(&fields)),
            Err(error) => {
                tracing::debug!(%error, "profile not read; the card shows what it has");
                None
            }
        };
        if let Some(profile) = &profile {
            self.show_me(user, profile);
        }
        let mut state = self.state();
        state.book.settle(user.as_str(), profile, now);
        let Some(open) = state
            .open
            .as_mut()
            .filter(|open| open.generation == generation)
        else {
            return;
        };
        open.waiting_profile = false;
        let card = card_of(&state);
        drop(state);
        self.vm.publish(card);
    }

    /// The name the open card's person goes by in the room it was opened from arrived. A
    /// name apart from their global one leads the card, with the global one under it.
    pub fn room_name_arrived(
        &self,
        generation: u64,
        answer: Result<Option<String>, ClientPortError>,
    ) {
        let name = answer.unwrap_or_else(|error| {
            tracing::debug!(%error, "room name not read; the card shows their global name");
            None
        });
        let mut state = self.state();
        let Some(open) = state
            .open
            .as_mut()
            .filter(|open| open.generation == generation)
        else {
            return;
        };
        if open.room_name == name {
            return;
        }
        open.room_name = name;
        let card = card_of(&state);
        drop(state);
        self.vm.publish(card);
    }

    /// The rooms in common with the open card's person arrived; named from `rooms`, the room
    /// list, in its order. Rooms not in the list (left meanwhile) are left out.
    pub fn mutual_arrived(
        &self,
        generation: u64,
        answer: Result<Vec<String>, ClientPortError>,
        rooms: &[RoomRow],
    ) {
        let ids = answer.unwrap_or_else(|error| {
            tracing::debug!(%error, "rooms in common not read");
            Vec::new()
        });
        let shared = || {
            rooms
                .iter()
                .filter(|row| ids.iter().any(|id| id == row.id.as_str()))
        };
        let chat = shared()
            .find(|row| row.kind == RoomKind::Direct)
            .map(|row| row.id.clone());
        let mutual: Arc<[MutualRoom]> = shared()
            .map(|row| MutualRoom {
                id: row.id.clone(),
                name: Arc::clone(&row.name),
            })
            .collect();
        let mut state = self.state();
        let Some(open) = state
            .open
            .as_mut()
            .filter(|open| open.generation == generation)
        else {
            return;
        };
        open.waiting_mutual = false;
        open.mutual = mutual;
        open.chat = chat;
        let card = card_of(&state);
        drop(state);
        self.vm.publish(card);
    }

    /// The signed-in user `own` changed their profile: what is held for them is stale. When
    /// their own card is open it waits for the new profile, and the generation to fetch it
    /// for is returned.
    pub fn own_changed(&self, own: &UserId) -> Option<u64> {
        let mut state = self.state();
        state.book.stale(own.as_str());
        let open = state.open.as_mut().filter(|open| &open.user == own)?;
        open.waiting_profile = true;
        let generation = open.generation;
        let card = card_of(&state);
        drop(state);
        self.vm.publish(card);
        Some(generation)
    }

    /// The open card's person's presence arrived. Returns whether the card `generation` is
    /// still open, so a refresh keeps going only while it is.
    pub fn presence_arrived(
        &self,
        generation: u64,
        answer: Result<SeenPresence, ClientPortError>,
    ) -> bool {
        let presence = match answer {
            Ok(seen) => presence_of(seen),
            Err(error) => {
                tracing::debug!(%error, "presence not read; the card shows none");
                None
            }
        };
        let mut state = self.state();
        let Some(open) = state
            .open
            .as_mut()
            .filter(|open| open.generation == generation)
        else {
            return false;
        };
        open.presence = presence;
        drop(state);
        self.tick(generation);
        true
    }

    /// Show the card `generation` as it is now, if it is still open: their presence, or the
    /// minute on their clock, may have moved on.
    pub fn tick(&self, generation: u64) {
        let state = self.state();
        if state.open.as_ref().is_none_or(|open| open.generation != generation) {
            return;
        }
        let card = card_of(&state);
        drop(state);
        if *self.vm.snapshot() != card {
            self.vm.publish(card);
        }
    }

    /// Start a presence refresh for the open card: its person and generation, unless no card
    /// is open or one is already on its way for it.
    pub fn start_refresh(&self) -> Option<(UserId, u64)> {
        let mut state = self.state();
        let (user, generation) = state
            .open
            .as_ref()
            .map(|open| (open.user.clone(), open.generation))?;
        if state.refreshing == Some(generation) {
            return None;
        }
        state.refreshing = Some(generation);
        drop(state);
        Some((user, generation))
    }

    /// Wait for `user`, whose card is open and offers it, to come online. `None` when it does
    /// not, or they are waited for already.
    pub fn wait_online(&self, user: &UserId) -> Option<Wait> {
        let mut state = self.state();
        let card = card_of(&state).filter(|card| &card.user == user)?;
        card.tell_when_online?;
        let room = state.open.as_ref().and_then(room_with)?;
        let number = state.waits.start(user)?;
        let card = card_of(&state);
        drop(state);
        let name = card.as_ref().map(|card| card.title.to_string());
        self.vm.publish(card);
        Some(Wait {
            number,
            name: name.unwrap_or_else(|| user.as_str().to_owned()),
            room,
        })
    }

    /// Whether the wait `number` for `user` is still on.
    pub fn still_waiting(&self, user: &UserId, number: u64) -> bool {
        self.state().waits.holds(user, number)
    }

    /// Stop waiting for `user` to come online.
    pub fn stop_waiting(&self, user: &UserId) {
        let mut state = self.state();
        state.waits.stop(user);
        let card = card_of(&state);
        drop(state);
        if *self.vm.snapshot() != card {
            self.vm.publish(card);
        }
    }

    /// Stop waiting for anyone.
    pub fn stop_all_waits(&self) {
        self.state().waits.stop_all();
    }

    /// How long a wait for someone sleeps before each time it asks.
    pub fn wait_every(&self) -> std::time::Duration {
        self.state().refresh_every.unwrap_or(PRESENCE_REFRESH)
    }

    /// The refresh for `generation` ended.
    pub fn refresh_ended(&self, generation: u64) {
        let mut state = self.state();
        if state.refreshing == Some(generation) {
            state.refreshing = None;
        }
    }

    /// How long a presence refresh waits before it asks: a minute, or until the next minute
    /// starts when the card shows the time where they are, so that clock stays right.
    pub fn refresh_every(&self) -> std::time::Duration {
        let state = self.state();
        if let Some(every) = state.refresh_every {
            return every;
        }
        let shows_time = card_of(&state).is_some_and(|card| card.local_time.is_some());
        let now = state.now_ms();
        drop(state);
        if shows_time {
            crate::local_time::until_next_minute(now).min(PRESENCE_REFRESH)
        } else {
            PRESENCE_REFRESH
        }
    }

    /// Read the time from `clock`, in milliseconds since the Unix epoch, from now on.
    pub fn set_wall_clock(&self, clock: fn() -> u64) {
        self.state().wall_clock = Some(clock);
    }

    /// Wait `every` before each presence refresh from now on.
    pub fn set_refresh_every(&self, every: std::time::Duration) {
        self.state().refresh_every = Some(every);
    }

    /// Whether the card `generation` is still the open one.
    pub fn is_open(&self, generation: u64) -> bool {
        self.state()
            .open
            .as_ref()
            .is_some_and(|open| open.generation == generation)
    }

    /// Close the open card; answers still on their way for it are dropped.
    pub fn close(&self) {
        let mut state = self.state();
        state.open = None;
        drop(state);
        self.vm.publish(None);
    }
}

/// A presence as the card shows it; `None` when their server does not tell.
pub const fn presence_of(seen: SeenPresence) -> Option<Presence> {
    Some(match seen {
        SeenPresence::Online => Presence::Online,
        SeenPresence::Unavailable => Presence::Away,
        SeenPresence::Busy => Presence::DoNotDisturb,
        SeenPresence::NeverActive | SeenPresence::Offline => Presence::Offline,
        SeenPresence::NotTold => return None,
    })
}

/// The room a notice about `open`'s person opens: the chat with them, else the room the card
/// was opened from, else any room in common.
fn room_with(open: &Open) -> Option<RoomId> {
    open.chat
        .clone()
        .or_else(|| open.room.clone())
        .or_else(|| open.mutual.first().map(|room| room.id.clone()))
}

/// Whether `open`'s person is waited for, or `None` when the card does not offer it.
fn waited_for(open: &Open, waits: &Waits) -> Option<bool> {
    let on = waits.is_on(&open.user);
    let away = open.presence.is_some_and(|now| now != Presence::Online);
    let offered = !open.is_me && away && room_with(open).is_some();
    (on || offered).then_some(on)
}

/// The card for what is open, from what the book holds.
/// The first part of `user`: `ada` of `@ada:example.org`.
fn local_part(user: &UserId) -> Arc<str> {
    let id = user.as_str();
    let part = id.trim_start_matches('@').split(':').next();
    Arc::from(part.unwrap_or(id))
}

fn card_of(state: &State) -> Option<ProfileCardVm> {
    let open = state.open.as_ref()?;
    let mut card = ProfileCardVm::opening(open.user.clone(), open.room.clone(), open.is_me);
    card.mutual_rooms = Arc::clone(&open.mutual);
    card.loading = open.waiting_profile || open.waiting_mutual;
    card.presence = open.presence;
    card.tell_when_online = waited_for(open, &state.waits);
    let held = state.book.peek(open.user.as_str());
    let global = held
        .as_deref()
        .and_then(|profile| profile.display_name.as_deref());
    let names = card_names(open.user.as_str(), global, open.room_name.as_deref());
    card.title = names.title.into();
    card.also_known_as = names.also_known_as.map(Into::into);
    let clock = state.time.clock();
    if let Some(profile) = held.as_deref() {
        card.avatar = profile.avatar.as_deref().map(Into::into);
        card.banner = profile.banner.as_deref().map(Into::into);
        card.about = profile.about.as_deref().map(Into::into);
        card.game_accounts = profile
            .game_accounts
            .iter()
            .map(|account| GameAccount {
                service: account.service.as_str().into(),
                name: account.name.as_str().into(),
            })
            .collect();
        card.pronouns = profile.pronouns.as_deref().map(Into::into);
        card.time_zone = profile.time_zone.as_deref().map(Into::into);
        card.local_time = profile
            .time_zone
            .as_deref()
            .and_then(|zone| crate::local_time::local_time(zone, state.now_ms(), &clock))
            .map(Into::into);
        card.status = profile.status.as_ref().map(|status| StatusVm {
            emoji: status.emoji.as_deref().map(Into::into),
            text: status.text.as_deref().map(Into::into),
        });
    }
    Some(card)
}

/// Ends a card's presence refresh when dropped, so a refresh future dropped before it ends
/// does not stop the next one from starting.
pub struct RefreshEnds {
    shared: Arc<ProfilesShared>,
    generation: u64,
}

impl RefreshEnds {
    pub const fn new(shared: Arc<ProfilesShared>, generation: u64) -> Self {
        Self { shared, generation }
    }
}

impl Drop for RefreshEnds {
    fn drop(&mut self) {
        self.shared.refresh_ended(self.generation);
    }
}

#[cfg(test)]
#[allow(clippy::panic, reason = "a test that panics is a failing test")]
mod tests {
    use super::*;
    use serde_json::json;

    fn me() -> UserId {
        UserId::new("@me:x")
    }

    fn bob() -> UserId {
        UserId::new("@bob:x")
    }

    fn fields(value: Value) -> Map<String, Value> {
        match value {
            Value::Object(fields) => fields,
            other => panic!("test profiles are objects, not {other}"),
        }
    }

    fn card(shared: &ProfilesShared) -> ProfileCardVm {
        shared
            .vm()
            .snapshot()
            .as_ref()
            .clone()
            .unwrap_or_else(|| panic!("no card is open"))
    }

    fn row(id: &str, name: &str) -> RoomRow {
        RoomRow::new(RoomId::new(id), name)
    }

    /// 2026-07-01 12:34:56 UTC.
    const fn at_12_34_56() -> u64 {
        1_782_909_296_000
    }

    #[test]
    fn a_card_showing_a_clock_refreshes_when_the_minute_turns() {
        let shared = ProfilesShared::new();
        shared.set_wall_clock(at_12_34_56);
        let now = Instant::now();
        let fetch = shared.open(bob(), None, &me(), now);
        assert_eq!(shared.refresh_every(), PRESENCE_REFRESH, "no zone yet");

        shared.profile_arrived(
            fetch.generation,
            &bob(),
            Ok(fields(json!({ "m.tz": "Europe/Paris" }))),
            now,
        );
        assert_eq!(card(&shared).local_time.as_deref(), Some("14:34"));
        assert_eq!(
            shared.refresh_every(),
            std::time::Duration::from_secs(4),
            "the refresh waits for the minute to turn"
        );

        shared.profile_arrived(
            fetch.generation,
            &bob(),
            Ok(fields(json!({ "m.tz": "Nowhere/Special" }))),
            now,
        );
        assert_eq!(
            card(&shared).local_time,
            None,
            "an unknown zone has no time"
        );
        assert_eq!(shared.refresh_every(), PRESENCE_REFRESH);
    }

    #[test]
    fn a_card_opens_at_once_with_the_user_id_and_asks_for_the_rest() {
        let shared = ProfilesShared::new();
        let fetch = shared.open(bob(), None, &me(), Instant::now());
        assert!(fetch.profile);
        let card = card(&shared);
        assert_eq!(card.title.as_ref(), "@bob:x");
        assert!(card.loading);
        assert!(!card.is_me);
    }

    #[test]
    fn the_profile_fills_the_card_in_when_it_arrives() {
        let shared = ProfilesShared::new();
        let now = Instant::now();
        let fetch = shared.open(bob(), None, &me(), now);
        shared.profile_arrived(
            fetch.generation,
            &bob(),
            Ok(fields(json!({
                "displayname": "Bob",
                "org.matrix.msc4426.status": { "emoji": "🎮", "text": "raiding" },
                "m.tz": "Europe/Paris",
            }))),
            now,
        );
        shared.mutual_arrived(fetch.generation, Ok(Vec::new()), &[]);

        let card = card(&shared);
        assert_eq!(card.title.as_ref(), "Bob");
        assert_eq!(card.time_zone.as_deref(), Some("Europe/Paris"));
        assert_eq!(
            card.status,
            Some(StatusVm {
                emoji: Some("🎮".into()),
                text: Some("raiding".into())
            })
        );
        assert!(!card.loading);
    }

    #[test]
    fn opening_a_held_profile_again_shows_it_without_asking() {
        let shared = ProfilesShared::new();
        let now = Instant::now();
        let first = shared.open(bob(), None, &me(), now);
        shared.profile_arrived(
            first.generation,
            &bob(),
            Ok(fields(json!({ "displayname": "Bob" }))),
            now,
        );
        shared.close();

        let again = shared.open(bob(), None, &me(), now);

        assert!(!again.profile);
        assert_eq!(card(&shared).title.as_ref(), "Bob");
    }

    #[test]
    fn rooms_in_common_are_named_in_room_list_order() {
        let shared = ProfilesShared::new();
        let fetch = shared.open(bob(), None, &me(), Instant::now());
        let rooms = [
            row("!a:x", "Alpha"),
            row("!b:x", "Beta"),
            row("!c:x", "Gamma"),
        ];

        shared.mutual_arrived(
            fetch.generation,
            Ok(vec![
                "!c:x".to_owned(),
                "!a:x".to_owned(),
                "!gone:x".to_owned(),
            ]),
            &rooms,
        );

        let names: Vec<_> = card(&shared)
            .mutual_rooms
            .iter()
            .map(|room| room.name.to_string())
            .collect();
        assert_eq!(names, ["Alpha", "Gamma"]);
    }

    #[test]
    fn an_answer_for_a_replaced_card_is_held_but_not_drawn() {
        let shared = ProfilesShared::new();
        let now = Instant::now();
        let for_bob = shared.open(bob(), None, &me(), now);
        shared.open(UserId::new("@carol:x"), None, &me(), now);

        shared.profile_arrived(
            for_bob.generation,
            &bob(),
            Ok(fields(json!({ "displayname": "Bob" }))),
            now,
        );

        assert_eq!(card(&shared).title.as_ref(), "@carol:x");
        let back = shared.open(bob(), None, &me(), now);
        assert!(!back.profile, "Bob's profile was held");
        assert_eq!(card(&shared).title.as_ref(), "Bob");
    }

    #[test]
    fn a_refused_profile_leaves_the_card_open_and_stops_loading() {
        let shared = ProfilesShared::new();
        let now = Instant::now();
        let fetch = shared.open(bob(), None, &me(), now);
        shared.profile_arrived(
            fetch.generation,
            &bob(),
            Err(ClientPortError::NotSignedIn),
            now,
        );
        shared.mutual_arrived(fetch.generation, Err(ClientPortError::NotSignedIn), &[]);

        let card = card(&shared);
        assert_eq!(card.title.as_ref(), "@bob:x");
        assert!(!card.loading);
    }

    #[test]
    fn closing_clears_the_card_and_drops_late_answers() {
        let shared = ProfilesShared::new();
        let fetch = shared.open(bob(), None, &me(), Instant::now());
        shared.close();
        shared.mutual_arrived(
            fetch.generation,
            Ok(vec!["!a:x".to_owned()]),
            &[row("!a:x", "A")],
        );
        assert!(shared.vm().snapshot().is_none());
    }

    #[test]
    fn my_own_card_says_so() {
        let shared = ProfilesShared::new();
        shared.open(me(), None, &me(), Instant::now());
        assert!(card(&shared).is_me);
    }

    #[test]
    fn changing_my_profile_reloads_my_open_card_and_no_one_elses() {
        let shared = ProfilesShared::new();
        let now = Instant::now();
        let mine = shared.open(me(), None, &me(), now);
        shared.profile_arrived(
            mine.generation,
            &me(),
            Ok(fields(json!({ "displayname": "Old" }))),
            now,
        );
        shared.mutual_arrived(mine.generation, Ok(Vec::new()), &[]);
        assert!(!card(&shared).loading);

        assert_eq!(shared.own_changed(&me()), Some(mine.generation));
        assert!(card(&shared).loading, "my card waits for the saved profile");

        let theirs = shared.open(bob(), None, &me(), now);
        assert_eq!(
            shared.own_changed(&me()),
            None,
            "Bob's card is not reloaded"
        );
        assert_ne!(theirs.generation, mine.generation);
    }
}
