//! The mention list, served through `DraftsApi`: which `@` or `#` is being typed in a draft, the room
//! members it offers, and whom the names picked into each draft mean.
//!
//! An `@` at the start of the text or after a space or opening bracket, followed by what is
//! typed up to the caret, is a [`MentionQuery`]. Each time a list opens, the room's joined
//! members are read afresh, so newcomers show; until the read ends the list answers from the
//! members read before. Picking replaces `@query` with the person's name and a space and
//! remembers whom that name means, per draft, until the draft is cleared. A name the user edits
//! afterwards no longer matches, and is sent as plain text.
//!
//! A `#` works the same way and offers the rooms the account is in, by the names the room list
//! has at that moment. A pick puts `#name` in the text, which goes out as a link to the room.
//!
//! Draft text is the user's message, so nothing here logs it.

use std::collections::HashMap;
use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use photon_client::Group;
use photon_client::RoomMember;
use photon_api::drafts::{
    MENTION_ROWS, MentionCandidate, MentionQuery, MentionSpan, MentionTarget, MentionsVm,
    ROOM_MENTION,
};
use photon_api::emoji::PickedEmoji;
use photon_api::media::MediaKey;
use photon_api::{DraftId, Observable, RoomId, UserId};

use crate::client_port::ClientPortError;
use crate::request_ui_wake;

/// How many rooms' people are kept: the ones looked at last. A list reads them again as it opens,
/// so a room that is dropped only shows nobody until that read ends.
const ROOMS_KEPT: usize = 8;

/// The longest query that still counts as one: past this, the `@` was not a mention.
const MAX_QUERY: usize = 64;

/// The mention list and the picks of every draft.
#[derive(Debug)]
pub struct MentionsShared {
    vm: Observable<MentionsVm>,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    /// Everyone who could be mentioned, per room, own account left out.
    members: HashMap<RoomId, Arc<[MentionCandidate]>>,
    /// The groups with somebody to notify, per room.
    groups: HashMap<RoomId, Arc<[MentionCandidate]>>,
    /// The rooms `members` and `groups` are of, the one read last at the end.
    read: Vec<RoomId>,
    /// A read of the members is under way for this room.
    loading: Option<RoomId>,
    /// Whom the names picked into each draft mean, oldest first.
    picks: HashMap<DraftId, Vec<MentionCandidate>>,
    /// The draft the caret was last reported in, its text then, and the caret.
    caret: Option<(DraftId, Arc<str>, usize)>,
    /// The rooms that could be linked to, while a `#` is being typed.
    rooms: Vec<MentionCandidate>,
    /// The user may notify everyone in the room of the draft the caret is in.
    notify_room: bool,
}

/// What [`MentionsShared::caret`] found: the room to read members of, if a list just opened.
pub enum Caret {
    Settled,
    ReadMembers(RoomId),
}

impl State {
    /// `room` was read just now: drop the people of the room read longest ago when there are
    /// more than [`ROOMS_KEPT`], but not of the one being typed in.
    fn keep_people_of(&mut self, room: &RoomId) {
        self.read.retain(|read| read != room);
        self.read.push(room.clone());
        if self.read.len() <= ROOMS_KEPT {
            return;
        }
        let typed_in = self.caret.as_ref().and_then(|(id, _, _)| room_of(id));
        let Some(oldest) = self.read.iter().position(|read| Some(read) != typed_in) else {
            return;
        };
        let dropped = self.read.remove(oldest);
        self.members.remove(&dropped);
        self.groups.remove(&dropped);
    }
}

impl MentionsShared {
    pub fn new() -> Self {
        Self {
            vm: Observable::new(MentionsVm::default(), request_ui_wake),
            state: Mutex::new(State::default()),
        }
    }

    pub const fn vm(&self) -> &Observable<MentionsVm> {
        &self.vm
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The caret is at byte `caret` of `text`, draft `id`'s text, where the user may or may
    /// not `notify_room`. Publishes the list, and says whether a list just opened and needs the
    /// room's members read.
    ///
    /// `rooms` gives the names of the rooms to offer, and is asked only for a `#`.
    pub fn caret(
        &self,
        id: &DraftId,
        text: Arc<str>,
        caret: usize,
        notify_room: bool,
        rooms: impl FnOnce() -> Vec<(RoomId, Arc<str>)>,
    ) -> Caret {
        let before = self.vm.snapshot();
        let typed = typed_query(&text, caret).map(|(sign, _)| sign);
        let rooms = match typed {
            Some(Sign::Room) => rooms().into_iter().map(other_room).collect(),
            Some(Sign::Person) | None => Vec::new(),
        };
        let mut state = self.state();
        state.rooms = rooms;
        state.caret = Some((id.clone(), text, caret));
        state.notify_room = notify_room;
        let next = settle(&state);
        let opened = next.query.as_ref().is_some_and(|query| {
            before.draft.as_ref() != Some(id)
                || before
                    .query
                    .as_ref()
                    .is_none_or(|was| was.start != query.start)
        });
        let read = match room_of(id) {
            Some(room) if opened && typed == Some(Sign::Person) && state.loading.as_ref() != Some(room) => {
                state.loading = Some(room.clone());
                Caret::ReadMembers(room.clone())
            }
            _ => Caret::Settled,
        };
        drop(state);
        self.publish(next);
        read
    }

    /// The members of `room` have been read, or failed to be.
    pub fn members_read(
        &self,
        room: &RoomId,
        own: &UserId,
        read: Result<Vec<RoomMember>, ClientPortError>,
    ) {
        let mut state = self.state();
        if state.loading.as_ref() == Some(room) {
            state.loading = None;
        }
        match read {
            Ok(members) => {
                let offered = candidates(&members, own);
                tracing::debug!(members = offered.len(), "room members read for mentions");
                state.members.insert(room.clone(), offered.into());
                state.keep_people_of(room);
            }
            Err(error) => {
                tracing::warn!(%error, "room members not read; the mention list keeps what it had");
            }
        }
        // The caret may have moved, or into another draft, while the read ran: settle against
        // where it is now.
        let next = settle(&state);
        drop(state);
        self.publish(next);
    }

    /// The groups of `room` have been read, after its members.
    pub fn groups_read(&self, room: &RoomId, groups: Vec<Group>) {
        let mut state = self.state();
        // Their people were not read, or are dropped again: there is nobody to notify.
        let Some(members) = state.members.get(room) else {
            return;
        };
        let offered = group_candidates(groups, members);
        state.groups.insert(room.clone(), offered.into());
        let next = settle(&state);
        drop(state);
        self.publish(next);
    }

    /// `target`, if the open list of draft `id` offers them, and the query a pick replaces.
    pub fn offered(
        &self,
        id: &DraftId,
        target: &MentionTarget,
    ) -> Option<(MentionQuery, MentionCandidate)> {
        let vm = self.vm.snapshot();
        if vm.draft.as_ref() != Some(id) {
            return None;
        }
        let query = vm.query.clone()?;
        let candidate = vm
            .results
            .iter()
            .find(|candidate| &candidate.target == target)?
            .clone();
        Some((query, candidate))
    }

    /// `candidate` was picked into draft `id`, whose text is now `text` with the caret at
    /// `caret`, just past the name.
    pub fn picked(&self, id: &DraftId, candidate: MentionCandidate, text: Arc<str>, caret: usize) {
        let mut state = self.state();
        state.picks.entry(id.clone()).or_default().push(candidate);
        state.caret = Some((id.clone(), text, caret));
        let next = settle(&state);
        drop(state);
        self.publish(next);
    }

    /// `emoji` under a name that means no other picture in draft `id`.
    pub fn emoji_named(&self, id: &DraftId, mut emoji: PickedEmoji) -> PickedEmoji {
        let picks = self.picks(id);
        let other = |name: &str, picture: &MediaKey| {
            picks.iter().any(|pick| {
                matches!(&pick.target, MentionTarget::Emoji(known)
                    if *known.name == *name && known.picture != *picture)
            })
        };
        let plain = Arc::clone(&emoji.name);
        for number in 2..=u32::MAX {
            if !other(&emoji.name, &emoji.picture) {
                break;
            }
            emoji.name = format!("{plain}~{number}").into();
        }
        emoji
    }

    /// The mentions in `body`, draft `id`'s text, from the names picked into it.
    pub fn outgoing(&self, id: &DraftId, body: &str) -> Vec<MentionSpan> {
        self.state()
            .picks
            .get(id)
            .map(|picked| mentions_in(body, picked))
            .unwrap_or_default()
    }

    /// The names picked into draft `id`, and whom they mean.
    pub fn picks(&self, id: &DraftId) -> Vec<MentionCandidate> {
        self.state().picks.get(id).cloned().unwrap_or_default()
    }

    /// Draft `id` came back from an earlier launch with these names picked into it.
    pub fn bring_back(&self, id: &DraftId, picked: Vec<MentionCandidate>) {
        if !picked.is_empty() {
            self.state().picks.insert(id.clone(), picked);
        }
    }

    /// Text with these names picked into it was added to draft `id`.
    pub fn add_picks(&self, id: &DraftId, picked: Vec<MentionCandidate>) {
        if !picked.is_empty() {
            self.state()
                .picks
                .entry(id.clone())
                .or_default()
                .extend(picked);
        }
    }

    /// Draft `id` was emptied: no name is left in it to mean anyone.
    pub fn forget_picks(&self, id: &DraftId) {
        self.state().picks.remove(id);
    }

    /// Draft `id` was cleared: forget its picks, and close its list.
    pub fn forget(&self, id: &DraftId) {
        let mut state = self.state();
        state.picks.remove(id);
        if state.caret.as_ref().is_some_and(|(at, _, _)| at == id) {
            state.caret = None;
        }
        let next = settle(&state);
        drop(state);
        self.publish(next);
    }

    fn publish(&self, next: MentionsVm) {
        if *self.vm.snapshot() != next {
            self.vm.publish(next);
        }
    }
}

/// The list for where the caret is now.
fn settle(state: &State) -> MentionsVm {
    let Some((id, text, caret)) = &state.caret else {
        return MentionsVm::default();
    };
    let typed = room_of(id).and_then(|room| Some((room, typed_query(text, *caret)?)));
    let results = match &typed {
        Some((room, (Sign::Person, query))) => {
            let members = state.members.get(*room).map(|members| &**members);
            // A bare `@` offers only people, so that a quick pick notifies one of them at most.
            let groups = state.groups.get(*room).filter(|_| !query.text.is_empty());
            let groups = groups.map(|groups| &**groups).unwrap_or_default();
            let offered = members.unwrap_or_default().iter().chain(groups);
            let mut people = matching(offered, &query.text);
            if state.notify_room && offers_room(&query.text) {
                people.insert(0, room_candidate());
                people.truncate(MENTION_ROWS);
            }
            people
        }
        Some((_, (Sign::Room, query))) => matching(state.rooms.iter(), &query.text),
        None => Vec::new(),
    };
    let query = typed.map(|(_, (_, query))| query);
    MentionsVm {
        draft: Some(id.clone()),
        query,
        results: results.into(),
    }
}

/// `groups` as the list offers them: each with its people who are in the room, given in `members`
/// without this account, and none that would notify nobody.
fn group_candidates(
    groups: Vec<Group>,
    members: &[MentionCandidate],
) -> Vec<MentionCandidate> {
    let present: HashSet<&str> = members
        .iter()
        .filter_map(|member| match &member.target {
            MentionTarget::User(user) => Some(user.as_str()),
            _ => None,
        })
        .collect();
    groups
        .into_iter()
        .filter_map(|group| {
            let people = group.members.iter().filter(|id| present.contains(id.as_str()));
            let people: Arc<[UserId]> = people.map(|id| UserId::new(id.as_str())).collect();
            (!people.is_empty()).then(|| MentionCandidate {
                target: MentionTarget::Group(people),
                name: format!("@{}", group.name).into(),
                avatar: None,
            })
        })
        .collect()
}

/// The room `id` as the list offers it.
fn other_room((id, name): (RoomId, Arc<str>)) -> MentionCandidate {
    MentionCandidate {
        target: MentionTarget::OtherRoom(id),
        name: format!("#{}", name.trim_start_matches('#')).into(),
        avatar: None,
    }
}

/// Whether `query` asks for `@room`: it starts the word, and is not empty, so a bare `@` and a
/// quick pick never notify everyone by accident.
fn offers_room(query: &str) -> bool {
    let word = ROOM_MENTION.trim_start_matches('@');
    !query.is_empty() && word.starts_with(&query.to_lowercase())
}

fn room_candidate() -> MentionCandidate {
    MentionCandidate {
        target: MentionTarget::Room,
        name: ROOM_MENTION.into(),
        avatar: None,
    }
}

/// The room a draft is typed in, if it is a composer's.
pub const fn room_of(id: &DraftId) -> Option<&RoomId> {
    match id {
        DraftId::Composer(room) | DraftId::Thread { room, .. } => Some(room),
        _ => None,
    }
}

/// Every whole-word place one of `picked`'s names appears in `body`, not overlapping, in body
/// order. Longer names are placed first, so "Alice Smith" wins over "Alice".
pub fn mentions_in(body: &str, picked: &[MentionCandidate]) -> Vec<MentionSpan> {
    let mut names: Vec<&MentionCandidate> = picked.iter().collect();
    // Of two rooms with one name, the one picked last is meant.
    names.reverse();
    names.sort_by_key(|candidate| std::cmp::Reverse(candidate.name.len()));
    names.dedup_by(|a, b| a.name == b.name);
    let mut found: Vec<MentionSpan> = Vec::new();
    for candidate in names {
        if candidate.name.is_empty() {
            continue;
        }
        for (start, _) in body.match_indices(&*candidate.name) {
            let end = start.saturating_add(candidate.name.len());
            let free = found
                .iter()
                .all(|taken| end <= taken.start || start >= taken.end);
            // The colons end an emoji wherever it stands.
            let is_emoji = matches!(candidate.target, MentionTarget::Emoji(_));
            if free && (is_emoji || word_edges(body, start, end)) {
                found.push(MentionSpan {
                    start,
                    end,
                    target: candidate.target.clone(),
                });
            }
        }
    }
    found.sort_by_key(|mention| mention.start);
    found
}

/// `body[start..end]` is not part of a longer word.
fn word_edges(body: &str, start: usize, end: usize) -> bool {
    let before = body
        .get(..start)
        .and_then(|head| head.chars().next_back())
        .is_none_or(|c| !c.is_alphanumeric());
    let after = body
        .get(end..)
        .and_then(|tail| tail.chars().next())
        .is_none_or(|c| !c.is_alphanumeric());
    before && after
}

/// What the character that opens the list asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sign {
    /// `@`
    Person,
    /// `#`
    Room,
}

/// The `@` or `#` being typed when the caret is at byte `caret` of `text`, if any: one at the
/// start or after a space or opening bracket, with no space between it and the caret.
fn typed_query(text: &str, caret: usize) -> Option<(Sign, MentionQuery)> {
    mention_query(text, caret, '@')
        .map(|query| (Sign::Person, query))
        .or_else(|| mention_query(text, caret, '#').map(|query| (Sign::Room, query)))
}

fn mention_query(text: &str, caret: usize, sign: char) -> Option<MentionQuery> {
    let head = text.get(..caret)?;
    let start = head.rfind(sign)?;
    let typed = head.get(start.saturating_add(1)..)?;
    if typed.chars().any(char::is_whitespace) || typed.len() > MAX_QUERY {
        return None;
    }
    let opens = head
        .get(..start)
        .and_then(|before| before.chars().next_back())
        .is_none_or(|c| c.is_whitespace() || matches!(c, '(' | '[' | '{' | '"' | '\''));
    opens.then(|| MentionQuery {
        start,
        end: caret,
        text: typed.into(),
    })
}

/// The people or rooms `members` offers for `query`, best first, at most [`MENTION_ROWS`].
///
/// Names that start with it come first, then names with a word that does, then user ids (their
/// local part) that do, then names or local parts holding it. Ties go alphabetically. Case does
/// not matter.
fn matching<'a>(
    members: impl Iterator<Item = &'a MentionCandidate>,
    query: &str,
) -> Vec<MentionCandidate> {
    let query = query.to_lowercase();
    let mut ranked: Vec<(u8, String, &MentionCandidate)> = members
        .filter_map(|candidate| {
            let (name, id) = match &candidate.target {
                // The local part only: every id holds its server, which would match everyone.
                MentionTarget::User(user) => (
                    candidate.name.to_lowercase(),
                    user.as_str()
                        .trim_start_matches('@')
                        .split(':')
                        .next()
                        .unwrap_or_default()
                        .to_lowercase(),
                ),
                // Nobody knows a room by its id.
                MentionTarget::OtherRoom(_) => (
                    candidate.name.trim_start_matches('#').to_lowercase(),
                    String::new(),
                ),
                MentionTarget::Group(_) => (
                    candidate.name.trim_start_matches('@').to_lowercase(),
                    String::new(),
                ),
                MentionTarget::Room | MentionTarget::Emoji(_) => return None,
            };
            let rank = if name.starts_with(&query) {
                0
            } else if name
                .split(|c: char| !c.is_alphanumeric())
                .any(|word| word.starts_with(&query))
            {
                1
            } else if !id.is_empty() && id.starts_with(&query) {
                2
            } else if name.contains(&query) || id.contains(&query) {
                3
            } else {
                return None;
            };
            // A name that is a user id sorts by its local part, not under '@'.
            Some((rank, name.trim_start_matches('@').to_owned(), candidate))
        })
        .collect();
    ranked.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    ranked
        .into_iter()
        .take(MENTION_ROWS)
        .map(|(_, _, candidate)| candidate.clone())
        .collect()
}

/// The name `member` set, if any that is not blank.
fn shown(member: &RoomMember) -> Option<&str> {
    member
        .display_name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
}

/// Everyone in `members` who could be mentioned: the own account left out, and anyone whose
/// name is blank or shared with another member named by their user id instead.
fn candidates(members: &[RoomMember], own: &UserId) -> Vec<MentionCandidate> {
    // Counted once, not for each member: a room can have tens of thousands.
    let mut called: HashMap<&str, usize> = HashMap::with_capacity(members.len());
    for name in members.iter().filter_map(shown) {
        let count = called.entry(name).or_default();
        *count = count.saturating_add(1);
    }
    members
        .iter()
        .filter(|member| member.user_id != own.as_str())
        .map(|member| {
            let name = shown(member).filter(|name| called.get(name) == Some(&1));
            MentionCandidate {
                target: MentionTarget::User(UserId::new(member.user_id.as_str())),
                name: name.unwrap_or(&member.user_id).into(),
                avatar: member.avatar.as_deref().map(Into::into),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests;
