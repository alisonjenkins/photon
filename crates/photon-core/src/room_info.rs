//! The open room panel, served through `RoomInfoApi`.
//!
//! Each open bumps a generation, so an answer for a panel that was closed or replaced is
//! dropped, and closing aborts the wait for the room's next change.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use futures_util::future::{AbortHandle, AbortRegistration};
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::UserId;
use photon_api::addresses::{AddressEdit, AddressFailure, RoomAddresses};
use photon_api::edit_room::{RoomEdit, RoomEditFailure, RoomEditPowers};
use photon_api::invite::AlreadyThere;
use photon_api::invite::{InviteFailure, InviteState};
use photon_api::invite::WhoIsThere;
use photon_api::join_requests::{Answer, JoinRequest};
use photon_api::room_access::AccessSpace;
use photon_api::room_access::WhoJoins;
use photon_api::room_info::RoomInfoVm;
use photon_api::room_notify::NotifyMode;
use photon_api::room_notify::RoomAlerts;
use photon_api::rooms::Membership;
use photon_api::rooms::RoomKind;
use photon_api::rooms::RoomRow;
use photon_client::RoomDetails;

use crate::addresses::client_edit;
use crate::client_port::ClientPortError;
use crate::moderation::level_of;
use crate::request_ui_wake;
use crate::room_rules::rules;

/// The open room panel.
#[derive(Debug)]
pub struct RoomInfoShared {
    vm: Observable<Option<RoomInfoVm>>,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    generation: u64,
    open: Option<Open>,
}

#[derive(Debug)]
struct Open {
    vm: RoomInfoVm,
    /// What was last read, which the next change differs from.
    read: Option<RoomDetails>,
    /// Stops the wait for the next change, while one runs.
    following: Option<AbortHandle>,
}

/// A wait for the open panel's next change.
pub struct Follow {
    pub generation: u64,
    pub room_id: String,
    pub known: RoomDetails,
    pub stop: AbortRegistration,
}

/// A notification choice being saved: the generation of the panel that shows it, if one does.
#[derive(Debug, Clone, Copy)]
pub struct NotifyTicket(Option<u64>);

impl Default for RoomInfoShared {
    fn default() -> Self {
        Self::new()
    }
}

impl RoomInfoShared {
    #[must_use]
    pub fn new() -> Self {
        Self {
            vm: Observable::new(None, request_ui_wake),
            state: Mutex::new(State::default()),
        }
    }

    pub const fn vm(&self) -> &Observable<Option<RoomInfoVm>> {
        &self.vm
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Open the panel as `vm`, replacing any open one. Returns the generation its room is read
    /// for.
    pub fn open(&self, vm: RoomInfoVm) -> u64 {
        let mut state = self.state();
        state.stop();
        state.generation = state.generation.wrapping_add(1);
        let generation = state.generation;
        state.open = Some(Open {
            vm: vm.clone(),
            read: None,
            following: None,
        });
        drop(state);
        self.vm.publish(Some(vm));
        generation
    }

    /// The details read for the panel opened as `generation` arrived, or could not be read.
    /// `rows` is the room list, for the names of spaces. Whether to go on following the room.
    pub fn arrived(
        &self,
        generation: u64,
        answer: Result<RoomDetails, ClientPortError>,
        rows: &[RoomRow],
    ) -> bool {
        let mut state = self.state();
        if state.generation != generation {
            return false;
        }
        let Some(open) = state.open.as_mut() else {
            return false;
        };
        open.following = None;
        open.vm.loading = false;
        let goes_on = answer.is_ok();
        match answer {
            Ok(details) => {
                open.vm.failed = false;
                fill(&mut open.vm, &details);
                open.vm.spaces = spaces_of(rows, &open.vm.room, &details);
                open.read = Some(details);
            }
            Err(error) => {
                tracing::debug!(%error, "room details not read; the panel shows what it has");
                // A panel that was read keeps what it shows; only the first read's failure
                // leaves gaps to explain.
                open.vm.failed = open.read.is_none();
            }
        }
        let vm = open.vm.clone();
        drop(state);
        self.vm.publish(Some(vm));
        goes_on
    }

    /// Start waiting for the open panel's next change, unless a wait runs or nothing was read.
    pub fn follow(&self) -> Option<Follow> {
        let mut state = self.state();
        let generation = state.generation;
        let open = state.open.as_mut()?;
        if open.following.is_some() {
            return None;
        }
        let known = open.read.clone()?;
        let (handle, stop) = AbortHandle::new_pair();
        open.following = Some(handle);
        let room_id = open.vm.room.to_string();
        drop(state);
        Some(Follow {
            generation,
            room_id,
            known,
            stop,
        })
    }

    /// Start saving `edits` to the open panel's room: the panel's generation, the room, and
    /// the edits that change something, trimmed. `None` when they are not to be sent.
    pub fn start_save(&self, edits: Vec<RoomEdit>) -> Option<(u64, RoomId, Vec<photon_client::RoomEdit>)> {
        let mut state = self.state();
        let generation = state.generation;
        let open = state.open.as_mut()?;
        let read = open.read.as_ref()?;
        if open.vm.saving {
            return None;
        }
        let refused = edits.iter().find_map(|edit| match edit {
            edit if !open.vm.may.allows(edit) => Some(RoomEditFailure::NotAllowed),
            RoomEdit::Needs(action, role) => {
                let given = open.vm.rules.iter().any(|rule| {
                    rule.action == *action && rule.choices.contains(role)
                });
                (!given).then_some(RoomEditFailure::NotAllowed)
            }
            RoomEdit::Picture(bytes) if photon_client::picture_type(bytes).is_none() => {
                Some(RoomEditFailure::NotAPicture)
            }
            _ => None,
        });
        let edits = edits
            .into_iter()
            .filter_map(|edit| changed(edit, read))
            .map(|edit| port_edit(edit, read.levels.everyone))
            .collect();
        open.vm.save_failure = refused;
        open.vm.saving = refused.is_none();
        let vm = open.vm.clone();
        drop(state);
        let room = vm.room.clone();
        self.vm.publish(Some(vm));
        refused.is_none().then_some((generation, room, edits))
    }

    /// The save for the panel opened as `generation` ended.
    pub fn save_ended(&self, generation: u64, failure: Option<RoomEditFailure>) {
        let mut state = self.state();
        if state.generation != generation {
            return;
        }
        let Some(open) = state.open.as_mut() else {
            return;
        };
        open.vm.saving = false;
        open.vm.save_failure = failure;
        let vm = open.vm.clone();
        drop(state);
        self.vm.publish(Some(vm));
    }

    /// Start making `room` notify as `choice`, shown at once if `room`'s panel is open.
    /// `None` when that panel is still saving a choice.
    pub fn start_notify(&self, room: &RoomId, choice: Option<NotifyMode>) -> Option<NotifyTicket> {
        let mut state = self.state();
        let generation = state.generation;
        let Some(open) = state.open.as_mut().filter(|open| open.vm.room == *room) else {
            return Some(NotifyTicket(None));
        };
        if open.vm.notify_saving {
            return None;
        }
        open.vm.notify_saving = true;
        open.vm.notify_failed = false;
        if let Some(notify) = &mut open.vm.notify {
            notify.chosen = choice;
        }
        let vm = open.vm.clone();
        drop(state);
        self.vm.publish(Some(vm));
        Some(NotifyTicket(Some(generation)))
    }

    /// This device tells about `room` as `alerts` now: show it if `room`'s panel is open.
    pub fn show_alerts(&self, room: &RoomId, alerts: RoomAlerts) {
        let mut state = self.state();
        let Some(open) = state.open.as_mut().filter(|open| open.vm.room == *room) else {
            return;
        };
        open.vm.alerts = alerts;
        let vm = open.vm.clone();
        drop(state);
        self.vm.publish(Some(vm));
    }

    /// The choice started with `ticket` was saved, or not: then the panel shows what the room
    /// still does.
    pub fn notify_ended(&self, ticket: NotifyTicket, saved: bool) {
        let mut state = self.state();
        if ticket.0 != Some(state.generation) {
            return;
        }
        let Some(open) = state.open.as_mut() else {
            return;
        };
        open.vm.notify_saving = false;
        open.vm.notify_failed = !saved;
        if !saved {
            open.vm.notify = open.read.as_ref().map(|read| read.notify);
        }
        let vm = open.vm.clone();
        drop(state);
        self.vm.publish(Some(vm));
    }

    /// Start inviting `user` to the open panel's room: the panel's generation and the room.
    /// `None` when nothing is to be sent.
    pub fn start_invite(&self, user: &UserId) -> Option<(u64, RoomId)> {
        let mut state = self.state();
        let generation = state.generation;
        let open = state.open.as_mut()?;
        if open.read.is_none() || matches!(open.vm.invite, InviteState::Sending(_)) {
            return None;
        }
        let may = open.vm.may_invite;
        open.vm.invite = if may {
            InviteState::Sending(user.clone())
        } else {
            InviteState::Failed(user.clone(), InviteFailure::NotAllowed)
        };
        let vm = open.vm.clone();
        drop(state);
        let room = vm.room.clone();
        self.vm.publish(Some(vm));
        may.then_some((generation, room))
    }

    /// The invite sent from the panel opened as `generation` ended.
    pub fn invite_ended(&self, generation: u64, ended: InviteState) {
        let mut state = self.state();
        if state.generation != generation {
            return;
        }
        let Some(open) = state.open.as_mut() else {
            return;
        };
        if let InviteState::Sent(user) = &ended {
            Arc::make_mut(&mut open.vm.there).insert(user.clone(), AlreadyThere::Invited);
        }
        open.vm.invite = ended;
        let vm = open.vm.clone();
        drop(state);
        self.vm.publish(Some(vm));
    }

    /// The open panel's generation and room, once the room is read.
    pub fn read_room(&self) -> Option<(u64, RoomId)> {
        let state = self.state();
        let open = state.open.as_ref()?;
        open.read.as_ref()?;
        Some((state.generation, open.vm.room.clone()))
    }

    /// Who is in the room of the panel opened as `generation`, or invited to it.
    pub fn there_arrived(&self, generation: u64, there: WhoIsThere) {
        let mut state = self.state();
        if state.generation != generation {
            return;
        }
        let Some(open) = state.open.as_mut() else {
            return;
        };
        open.vm.there = Arc::new(there);
        let vm = open.vm.clone();
        drop(state);
        self.vm.publish(Some(vm));
    }

    /// Start reading the addresses of the open panel's room: the panel's generation and the
    /// room. `None` when they are not to be read.
    pub fn start_addresses(&self) -> Option<(u64, RoomId)> {
        let mut state = self.state();
        let generation = state.generation;
        let open = state.open.as_mut()?;
        if open.read.is_none() || open.vm.addresses.busy {
            return None;
        }
        open.vm.addresses.busy = true;
        open.vm.addresses.failure = None;
        let vm = open.vm.clone();
        drop(state);
        let room = vm.room.clone();
        self.vm.publish(Some(vm));
        Some((generation, room))
    }

    /// Start making `edit` to the addresses of the open panel's room: the panel's generation,
    /// the room, and the edit as the client takes it. `None` when nothing is to be sent.
    pub fn start_address_edit(
        &self,
        edit: AddressEdit,
    ) -> Option<(u64, RoomId, photon_client::AddressEdit)> {
        let mut state = self.state();
        let generation = state.generation;
        let open = state.open.as_mut()?;
        if open.vm.addresses.busy {
            return None;
        }
        let read = open.vm.addresses.read.as_ref()?;
        let edit = if open.vm.may.addresses {
            client_edit(edit, read)
        } else {
            Err(AddressFailure::NotAllowed)
        };
        open.vm.addresses.failure = edit.as_ref().err().copied();
        let edit = edit.ok().flatten();
        open.vm.addresses.busy = edit.is_some();
        let vm = open.vm.clone();
        drop(state);
        let room = vm.room.clone();
        self.vm.publish(Some(vm));
        edit.map(|edit| (generation, room, edit))
    }

    /// The addresses read for the panel opened as `generation`, after a change that ended in
    /// `failure`, if there was one. `server` is the account's.
    pub fn addresses_read(
        &self,
        generation: u64,
        answer: Result<photon_client::RoomAddresses, ClientPortError>,
        failure: Option<AddressFailure>,
        server: &str,
    ) {
        let mut state = self.state();
        if state.generation != generation {
            return;
        }
        let Some(open) = state.open.as_mut() else {
            return;
        };
        let shown = &mut open.vm.addresses;
        shown.busy = false;
        shown.failure = failure;
        match answer {
            Ok(read) => shown.read = Some(addresses(&read, server)),
            Err(error) => {
                tracing::warn!(%error, "room addresses not read");
                shown.failure = failure.or(Some(AddressFailure::NotRead));
            }
        }
        let vm = open.vm.clone();
        drop(state);
        self.vm.publish(Some(vm));
    }

    /// Start answering `user`, who asks to join the open panel's room: the panel's generation
    /// and the room. `None` when nothing is to be sent.
    pub fn start_answer(&self, user: &UserId, answer: Answer) -> Option<(u64, RoomId)> {
        let mut state = self.state();
        let generation = state.generation;
        let open = state.open.as_mut()?;
        let may = match answer {
            Answer::LetIn => open.vm.may_invite,
            Answer::Refuse => open.vm.requests.may_refuse,
        };
        let requests = &mut open.vm.requests;
        let asks = requests.people.iter().any(|person| person.user == *user);
        if !may || !asks || requests.answering.is_some() {
            return None;
        }
        requests.answering = Some(user.clone());
        requests.failed = false;
        let vm = open.vm.clone();
        drop(state);
        let room = vm.room.clone();
        self.vm.publish(Some(vm));
        Some((generation, room))
    }

    /// The answer to `user` sent from the panel opened as `generation` was taken, or not.
    pub fn answer_ended(&self, generation: u64, user: &UserId, taken: bool) {
        let mut state = self.state();
        if state.generation != generation {
            return;
        }
        let Some(open) = state.open.as_mut() else {
            return;
        };
        let requests = &mut open.vm.requests;
        requests.answering = None;
        requests.failed = !taken;
        if taken {
            let left = requests.people.iter().filter(|person| person.user != *user);
            requests.people = left.cloned().collect();
        }
        let vm = open.vm.clone();
        drop(state);
        self.vm.publish(Some(vm));
    }

    /// Close the panel if it shows `room`, which is gone.
    pub fn close_room(&self, room: &RoomId) {
        let shows = self
            .state()
            .open
            .as_ref()
            .is_some_and(|open| open.vm.room == *room);
        if shows {
            self.close();
        }
    }

    /// Close the open panel; answers still on their way for it are dropped.
    pub fn close(&self) {
        let mut state = self.state();
        state.stop();
        if state.open.take().is_none() {
            return;
        }
        drop(state);
        self.vm.publish(None);
    }
}

impl State {
    fn stop(&self) {
        if let Some(following) = self.open.as_ref().and_then(|open| open.following.as_ref()) {
            following.abort();
        }
    }
}

/// `edit` with its text trimmed, unless the room is already like that.
fn changed(edit: RoomEdit, read: &RoomDetails) -> Option<RoomEdit> {
    match edit {
        RoomEdit::Name(name) => {
            let name = name.trim();
            (name != read.name).then(|| RoomEdit::Name(name.to_owned()))
        }
        RoomEdit::Topic(topic) => {
            let topic = topic.trim();
            let now = read.topic.as_deref().unwrap_or_default().trim();
            (topic != now).then(|| RoomEdit::Topic(topic.to_owned()))
        }
        RoomEdit::Picture(bytes) => Some(RoomEdit::Picture(bytes)),
        RoomEdit::NoPicture => read.avatar.is_some().then_some(RoomEdit::NoPicture),
        RoomEdit::Joins(choice) => {
            (read.access.joins != WhoJoins::Chosen(choice)).then_some(RoomEdit::Joins(choice))
        }
        RoomEdit::JoinsFrom(spaces) => {
            let now: HashSet<&str> = read.let_in.iter().map(String::as_str).collect();
            let then: HashSet<&str> = spaces.iter().map(RoomId::as_str).collect();
            (now != then).then_some(RoomEdit::JoinsFrom(spaces))
        }
        RoomEdit::Reads(who) => {
            (read.access.reads != Some(who)).then_some(RoomEdit::Reads(who))
        }
        RoomEdit::Needs(action, role) => {
            let level = level_of(role, read.levels.everyone);
            let now = read.levels.needed.contains(&(action, level));
            (!now).then_some(RoomEdit::Needs(action, role))
        }
        RoomEdit::Keeps(keep) => {
            let now = read.access.keeps?.asked;
            (now != keep.age()).then_some(RoomEdit::Keeps(keep))
        }
    }
}

fn addresses(read: &photon_client::RoomAddresses, server: &str) -> RoomAddresses {
    RoomAddresses {
        main: read.main.as_deref().map(Arc::from),
        others: read.others.iter().map(|other| Arc::from(other.as_str())).collect(),
        listed: read.listed,
        server: Arc::from(server),
    }
}

/// `edit` as the client takes it, in a room that gives `everyone` that power level.
fn port_edit(edit: RoomEdit, everyone: i64) -> photon_client::RoomEdit {
    match edit {
        RoomEdit::Name(name) => photon_client::RoomEdit::Name(name),
        RoomEdit::Topic(topic) => photon_client::RoomEdit::Topic(topic),
        RoomEdit::Picture(bytes) => photon_client::RoomEdit::Picture(bytes),
        RoomEdit::NoPicture => photon_client::RoomEdit::NoPicture,
        RoomEdit::Joins(choice) => photon_client::RoomEdit::Joins(choice),
        RoomEdit::JoinsFrom(spaces) => photon_client::RoomEdit::JoinsFrom(
            spaces.iter().map(ToString::to_string).collect(),
        ),
        RoomEdit::Reads(who) => photon_client::RoomEdit::Reads(who),
        RoomEdit::Needs(action, role) => {
            photon_client::RoomEdit::Needs(action, level_of(role, everyone))
        }
        RoomEdit::Keeps(keep) => photon_client::RoomEdit::Keeps(keep),
    }
}

fn request(asked: &photon_client::JoinRequest) -> JoinRequest {
    let one_line = |words: &str| words.split_whitespace().collect::<Vec<_>>().join(" ");
    let words = |words: &Option<String>| {
        let words = words.as_deref().map(one_line);
        words.filter(|words| !words.is_empty()).map(Arc::from)
    };
    JoinRequest {
        user: UserId::new(asked.user_id.as_str()),
        name: words(&asked.display_name).unwrap_or_else(|| Arc::from(asked.user_id.as_str())),
        avatar: asked.avatar.as_deref().map(Arc::from),
        reason: words(&asked.reason),
    }
}

/// The spaces whose members can be let join `room`: those in `rows` that hold it, by name, and
/// then the others let in now, which this account is not in or which do not list it.
fn spaces_of(rows: &[RoomRow], room: &RoomId, details: &RoomDetails) -> Arc<[AccessSpace]> {
    if !details.access.takes_spaces {
        return Arc::default();
    }
    let row_of = |id: &str| rows.iter().find(|row| row.id.as_str() == id);
    let mut spaces: Vec<AccessSpace> = rows
        .iter()
        .filter(|row| row.membership == Membership::Joined)
        .filter(|row| matches!(&row.kind, RoomKind::Space { children } if children.contains(room)))
        .map(|row| AccessSpace {
            space: row.id.clone(),
            name: Some(Arc::clone(&row.name)),
            let_in: details.let_in.iter().any(|id| id == row.id.as_str()),
        })
        .collect();
    spaces.sort_by_cached_key(|space| space.name.as_ref().map(|name| name.to_lowercase()));
    for id in &details.let_in {
        if !spaces.iter().any(|space| space.space.as_str() == id) {
            spaces.push(AccessSpace {
                space: RoomId::new(id.as_str()),
                name: row_of(id).map(|row| Arc::clone(&row.name)),
                let_in: true,
            });
        }
    }
    spaces.into()
}

fn fill(vm: &mut RoomInfoVm, details: &RoomDetails) {
    vm.name = Arc::from(details.name.as_str());
    vm.topic = details.topic.as_deref().map(Arc::from);
    vm.avatar = details.avatar.as_ref().map(|media| Arc::from(media.key()));
    vm.encrypted = details.encrypted;
    vm.access = Some(details.access);
    vm.rules = rules(&details.levels, details.may.rules);
    vm.people = Some(details.people);
    vm.bots = details.bots;
    vm.direct = details.direct;
    vm.may_invite = details.may_invite;
    vm.requests.people = details.requests.iter().map(request).collect();
    vm.requests.may_refuse = details.may_refuse;
    // What is being saved shows until it is known to have failed.
    if !vm.notify_saving {
        vm.notify = Some(details.notify);
    }
    vm.may = RoomEditPowers {
        name: details.may.name,
        topic: details.may.topic,
        picture: details.may.picture,
        joins: details.may.joins,
        reads: details.may.reads,
        rules: details.may.rules,
        addresses: details.may.addresses,
        keeps: details.may.keeps,
    };
}
