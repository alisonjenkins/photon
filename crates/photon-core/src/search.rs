//! The open message search, served through `SearchApi` (spec 015 US11).
//!
//! Each search bumps a generation, so the answer to one that was replaced is dropped, and one
//! still waiting for a pause in the typing never reaches the index.

#![allow(
    clippy::significant_drop_tightening,
    reason = "the state stays locked until what changed is ready to publish"
)]

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::time::Duration;

use photon_api::EventId;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::UserId;
use photon_api::rooms::Membership;
use photon_api::rooms::RoomKind;
use photon_api::rooms::RoomRow;
use photon_api::search::HitRow;
use photon_api::search::MENTIONS_ME;
use photon_api::search::SearchScope;
use photon_api::search::SearchVm;
use photon_client::RoomMember;
use photon_client::SearchHit;
use photon_client::SearchPage;
use photon_client::SearchQuery;
use photon_text::tr;

use crate::client_port::ClientPortError;
use crate::local_time::Clock;
use crate::present::doubt_about;
use crate::recent_emoji;
use crate::request_ui_wake;
use crate::settings::sections::time::TimePrefs;

mod asked;
mod found;
mod suggest;

use asked::Asked;
use suggest::Known;

/// How long the typing pauses before the index is searched.
const PAUSE: Duration = Duration::from_millis(150);

/// How many searches are offered again.
const RECENT: usize = 5;

/// Someone whose messages can be asked for by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    pub id: Arc<str>,
    pub name: Arc<str>,
}

impl Person {
    #[must_use]
    pub fn new(id: &str, name: &str) -> Self {
        Self {
            id: Arc::from(id),
            name: Arc::from(name),
        }
    }

    /// Whether `typed`, in lower case, is in the person's name or starts their id.
    #[must_use]
    pub fn matches(&self, typed: &str) -> bool {
        self.name.to_lowercase().contains(typed) || self.local().to_lowercase().starts_with(typed)
    }

    /// Whether `typed`, in lower case, is all of their name or id.
    fn is_called(&self, typed: &str) -> bool {
        plain(&self.name) == typed || self.local().to_lowercase() == typed
    }

    /// Their user id without its `@` and server.
    fn local(&self) -> &str {
        let id = self.id.trim_start_matches('@');
        id.split_once(':').map_or(id, |(local, _)| local)
    }
}

/// `name` as names are compared: in lower case, without quotes, which cannot be typed.
fn plain(name: &str) -> String {
    name.replace('"', "").to_lowercase()
}

/// What to ask the index, and which search asks it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    pub generation: u64,
    pub query: SearchQuery,
    pub skip: usize,
}

/// The open search.
#[derive(Debug)]
pub struct SearchShared {
    vm: Observable<Option<SearchVm>>,
    state: Mutex<State>,
}

#[derive(Debug)]
struct State {
    generation: u64,
    open: Option<SearchVm>,
    /// Whose names are known: the members of the open room, then those who wrote what was
    /// found.
    people: Vec<Person>,
    /// The search whose results are shown, to go on from, and how far it got.
    last: Option<(SearchQuery, usize)>,
    /// Newest first.
    recent: Vec<Arc<str>>,
    pause: Duration,
    /// How the results tell the time, and where a day typed starts.
    time: TimePrefs,
}

impl SearchShared {
    #[must_use]
    pub fn new() -> Self {
        Self {
            vm: Observable::new(None, request_ui_wake),
            state: Mutex::new(State {
                generation: 0,
                open: None,
                people: Vec::new(),
                last: None,
                recent: Vec::new(),
                pause: PAUSE,
                time: TimePrefs::default(),
            }),
        }
    }

    pub const fn vm(&self) -> &Observable<Option<SearchVm>> {
        &self.vm
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Tell times as `prefs` say from the next search on.
    pub fn use_time(&self, prefs: &TimePrefs) {
        self.state().time = prefs.clone();
    }

    /// Open the search on `room`, the open one, or move it there. The text stays, and its
    /// results do until they are replaced.
    pub fn open(&self, room: Option<&RoomRow>, rooms: &[RoomRow]) {
        let mut state = self.state();
        let moved = state.open.as_ref().map(|vm| vm.room.as_ref()) != Some(room.map(|row| &row.id));
        if moved {
            state.people.clear();
        }
        let vm = state.open.get_or_insert_default();
        vm.room = room.map(|room| room.id.clone());
        vm.room_name = room.map(|room| Arc::clone(&room.name));
        self.offer(state, rooms);
    }

    /// The members of `room` arrived: they can be named.
    pub fn members(&self, room: &RoomId, members: Vec<RoomMember>, rooms: &[RoomRow]) {
        let mut state = self.state();
        if state.open.as_ref().and_then(|vm| vm.room.as_ref()) != Some(room) {
            return;
        }
        for member in members {
            let name = member.display_name.as_deref().unwrap_or(&member.user_id);
            know(&mut state.people, &member.user_id, name);
        }
        self.offer(state, rooms);
    }

    /// Publish the search with what can be typed next.
    fn offer(&self, mut state: MutexGuard<'_, State>, rooms: &[RoomRow]) {
        let State {
            open,
            people,
            recent,
            ..
        } = &mut *state;
        let Some(vm) = open.as_mut() else {
            return;
        };
        let rooms: Vec<Arc<str>> = searchable(rooms).map(|room| Arc::clone(&room.name)).collect();
        vm.suggestions = suggest::suggest(
            &vm.text,
            Known {
                people,
                rooms: &rooms,
                recent,
            },
        );
        self.publish(state);
    }

    fn publish(&self, state: MutexGuard<'_, State>) {
        let vm = state.open.clone();
        drop(state);
        self.vm.publish(vm);
    }

    /// Take `text` as what is searched for. Returns the generation to search for, or `None`
    /// when it is the text there is, or the search is closed.
    pub fn typed(&self, text: &str, rooms: &[RoomRow]) -> Option<u64> {
        let mut state = self.state();
        let vm = state.open.as_mut().filter(|vm| *vm.text != *text)?;
        vm.text = Arc::from(text);
        let generation = begin(&mut state);
        self.offer(state, rooms);
        Some(generation)
    }

    /// Search `scope` from now on. Returns the generation to search for, or `None` when it is
    /// the scope there is, or the search is closed.
    pub fn scoped(&self, scope: SearchScope) -> Option<u64> {
        let mut state = self.state();
        let vm = state.open.as_mut().filter(|vm| vm.scope != scope)?;
        vm.scope = scope;
        let generation = begin(&mut state);
        self.publish(state);
        Some(generation)
    }

    /// Search every room for messages that mention the user, whatever was searched for before.
    /// Returns the generation to search for, or `None` when the search is closed.
    pub fn mentions(&self, rooms: &[RoomRow]) -> Option<u64> {
        let mut state = self.state();
        let vm = state.open.as_mut()?;
        vm.text = Arc::from(MENTIONS_ME);
        vm.scope = SearchScope::Everywhere;
        let generation = begin(&mut state);
        self.offer(state, rooms);
        Some(generation)
    }

    /// Search again for the text there is. Returns the generation to search for.
    pub fn again(&self) -> Option<u64> {
        let mut state = self.state();
        state.open.as_ref()?;
        let generation = begin(&mut state);
        self.publish(state);
        Some(generation)
    }

    /// What search `generation` asks the index. `None` when a newer search replaced it, or
    /// when there is nothing to ask, which is then shown.
    pub fn ask(
        &self,
        generation: u64,
        own: &UserId,
        rooms: &[RoomRow],
        now_ms: u64,
    ) -> Option<Ask> {
        let mut state = self.state();
        if state.generation != generation {
            return None;
        }
        let State {
            open,
            people,
            last,
            time,
            ..
        } = &mut *state;
        let vm = open.as_mut()?;
        let asked = Asked::read(&vm.text, now_ms, time.clock().zone());
        let nothing = asked.is_empty();
        let mut problem = asked.unclear.first().map(|typed| unclear(typed));
        let query = match resolve(asked, vm, people, own, rooms) {
            Ok(query) if !nothing => Some(query),
            Ok(_) => None,
            Err(unknown) => {
                problem = Some(unknown);
                None
            }
        };
        vm.problem = problem.map(Arc::from);
        if query.is_none() {
            vm.searching = false;
            vm.more = false;
            vm.hits = Arc::from([]);
            *last = None;
        }
        self.publish(state);
        Some(Ask {
            generation,
            query: query?,
            skip: 0,
        })
    }

    /// What to ask the index for the results after those shown.
    pub fn ask_more(&self) -> Option<Ask> {
        let mut state = self.state();
        let generation = state.generation;
        let (query, skip) = state.last.clone()?;
        let vm = state.open.as_mut().filter(|vm| vm.more && !vm.searching)?;
        vm.searching = true;
        self.publish(state);
        Some(Ask {
            generation,
            query,
            skip,
        })
    }

    /// The index's answer to `ask`.
    pub fn answered(
        &self,
        ask: Ask,
        answer: Result<SearchPage, ClientPortError>,
        rooms: &[RoomRow],
    ) {
        let mut state = self.state();
        if state.generation != ask.generation {
            return;
        }
        let State {
            open,
            people,
            last,
            time,
            ..
        } = &mut *state;
        let Some(vm) = open.as_mut() else {
            return;
        };
        vm.searching = false;
        match answer {
            Ok(page) => {
                for hit in &page.hits {
                    if let Some(name) = &hit.sender.display_name {
                        know(people, &hit.sender.user_id, name);
                    }
                }
                let mut hits = if ask.skip == 0 {
                    Vec::new()
                } else {
                    vm.hits.to_vec()
                };
                let clock = time.clock();
                for hit in &page.hits {
                    let next = row(hit, &ask.query, rooms, &clock);
                    // A message that arrived since moves the rest down by one. A message can
                    // be there twice, once for each reaction to it.
                    if !hits.iter().any(|row| {
                        (&row.event, &row.sender, &row.reaction)
                            == (&next.event, &next.sender, &next.reaction)
                    }) {
                        hits.push(next);
                    }
                }
                vm.hits = hits.into();
                vm.more = page.next.is_some();
                *last = page.next.map(|next| (ask.query, next));
            }
            Err(error) => {
                tracing::warn!(%error, cause = ?std::error::Error::source(&error), "message search failed");
                vm.problem = Some(Arc::from(error.to_string()));
            }
        }
        self.publish(state);
    }

    /// Offer the text there is again.
    pub fn keep(&self) {
        let mut state = self.state();
        let Some(text) = state.open.as_ref().map(|vm| vm.text.trim().to_owned()) else {
            return;
        };
        if text.is_empty() {
            return;
        }
        let mut recent: Vec<String> = state.recent.iter().map(ToString::to_string).collect();
        recent_emoji::remember(&mut recent, &text, RECENT);
        state.recent = recent.into_iter().map(Arc::from).collect();
    }

    /// Close the search and drop any answer on its way.
    pub fn close(&self) {
        let mut state = self.state();
        if state.open.take().is_none() {
            return;
        }
        state.generation = state.generation.wrapping_add(1);
        state.last = None;
        state.people.clear();
        self.publish(state);
    }

    /// The account signed out: nothing it searched for is kept.
    pub fn clear(&self) {
        self.state().recent.clear();
        self.close();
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

impl Default for SearchShared {
    fn default() -> Self {
        Self::new()
    }
}

/// Start a search, replacing the one before it.
fn begin(state: &mut State) -> u64 {
    state.generation = state.generation.wrapping_add(1);
    if let Some(vm) = state.open.as_mut() {
        vm.searching = !vm.text.trim().is_empty();
        vm.problem = None;
    }
    state.generation
}

fn know(people: &mut Vec<Person>, id: &str, name: &str) {
    if !people.iter().any(|person| *person.id == *id) {
        people.push(Person::new(id, name));
    }
}

/// The rooms that can be searched. A space holds no messages.
fn searchable(rooms: &[RoomRow]) -> impl Iterator<Item = &RoomRow> {
    rooms.iter().filter(|room| {
        room.membership == Membership::Joined && !matches!(room.kind, RoomKind::Space { .. })
    })
}

fn unclear(typed: &str) -> String {
    tr!("“{typed}” is not something Photon can search by.", typed = typed)
}

/// `asked` with its names as ids, or what is not known.
fn resolve(
    asked: Asked,
    vm: &SearchVm,
    people: &[Person],
    own: &UserId,
    rooms: &[RoomRow],
) -> Result<SearchQuery, String> {
    let ids = |names: &[String]| {
        let found: Result<Vec<_>, _> = names
            .iter()
            .map(|name| people_called(name, people, own))
            .collect();
        found.map(|found| found.concat())
    };
    let scope = if asked.rooms.is_empty() {
        match (&vm.room, vm.scope) {
            _ if asked.direct => photon_client::SearchScope::DirectMessages,
            (Some(room), SearchScope::Room) => {
                photon_client::SearchScope::Rooms(vec![room.to_string()])
            }
            _ => photon_client::SearchScope::Everywhere,
        }
    } else {
        let mut found = Vec::new();
        for name in &asked.rooms {
            found.extend(rooms_called(name, rooms, asked.direct)?);
        }
        photon_client::SearchScope::Rooms(found)
    };
    Ok(SearchQuery {
        senders: ids(&asked.from)?,
        mentions: ids(&asked.mentions)?,
        reacted_to: ids(&asked.reacted_to)?,
        replied_to: ids(&asked.replied_to)?,
        words: asked.words,
        scope,
        has: asked.has,
        in_thread: asked.in_thread,
        from_ms: asked.from_ms,
        until_ms: asked.until_ms,
    })
}

/// The ids of everyone `name` can mean: those called just that, else those whose name it is
/// part of.
fn people_called(name: &str, people: &[Person], own: &UserId) -> Result<Vec<String>, String> {
    if crate::timeline::parse_user_id(name).is_some() {
        return Ok(vec![name.to_owned()]);
    }
    let typed = plain(name.trim_start_matches('@'));
    if typed == "me" {
        return Ok(vec![own.to_string()]);
    }
    let ids = |found: &dyn Fn(&Person) -> bool| -> Vec<String> {
        people
            .iter()
            .filter(|person| found(person))
            .map(|person| person.id.to_string())
            .collect()
    };
    let exact = ids(&|person| person.is_called(&typed));
    let found = if exact.is_empty() {
        ids(&|person| person.matches(&typed))
    } else {
        exact
    };
    if found.is_empty() {
        return Err(tr!(
            "Nobody here is called “{name}”. You can use their whole user id, like @name:example.org.", name = name
        ));
    }
    Ok(found)
}

/// The ids of the rooms `name` can mean, chosen as people are.
fn rooms_called(name: &str, rooms: &[RoomRow], direct: bool) -> Result<Vec<String>, String> {
    let typed = plain(name.trim_start_matches('#'));
    let ids = |found: &dyn Fn(&RoomRow) -> bool| -> Vec<String> {
        searchable(rooms)
            .filter(|room| !direct || room.kind == RoomKind::Direct)
            .filter(|room| found(room))
            .map(|room| room.id.to_string())
            .collect()
    };
    let exact = ids(&|room| {
        let called = plain(&room.name);
        called.trim_start_matches('#') == typed || room.id.as_str() == name
    });
    let found = if exact.is_empty() {
        ids(&|room| plain(&room.name).contains(&typed))
    } else {
        exact
    };
    if found.is_empty() {
        return Err(tr!("You are in no room called “{name}”.", name = name));
    }
    Ok(found)
}

fn row(
    hit: &SearchHit,
    query: &SearchQuery,
    rooms: &[RoomRow],
    clock: &Clock,
) -> HitRow {
    let room_name = rooms
        .iter()
        .find(|room| room.id.as_str() == hit.room_id)
        .map_or_else(|| Arc::from(hit.room_id.as_str()), |room| Arc::clone(&room.name));
    HitRow {
        room: RoomId::new(hit.room_id.as_str()),
        event: EventId::new(hit.event_id.as_str()),
        room_name,
        sender: Arc::from(
            hit.sender
                .display_name
                .as_deref()
                .unwrap_or(&hit.sender.user_id),
        ),
        sent: Arc::from(format!(
            "{} {}",
            clock.day(hit.sent_ms),
            clock.time(hit.sent_ms)
        )),
        reaction: hit.reaction.as_deref().map(reaction_shown),
        in_thread: hit.thread_root.is_some(),
        trust: doubt_about(&hit.decryption),
        text: found::excerpt(&hit.text, &query.words),
    }
}

/// The longest reaction shown whole. An emoji can take several letters, and a reaction can be
/// any text at all.
const REACTION_LETTERS: usize = 24;

/// What someone reacted with, on one short line.
fn reaction_shown(key: &str) -> Arc<str> {
    if key.starts_with("mxc://") {
        return Arc::from("a picture");
    }
    let mut letters = key.chars().filter(|letter| !letter.is_control());
    let mut shown: String = letters.by_ref().take(REACTION_LETTERS).collect();
    if letters.next().is_some() {
        shown.push('…');
    }
    Arc::from(shown)
}

#[cfg(test)]
#[allow(clippy::panic, reason = "a test that panics is a failing test")]
mod tests;
