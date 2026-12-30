//! The room list, opening rooms, creating them, direct messages and invites, served through
//! `RoomsApi`.

use std::collections::BTreeSet;
use std::collections::HashSet;
use std::error::Error as _;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use photon_client::CallIntent;
use photon_client::Inviter;
use photon_client::UnreadThreads;
use photon_client::{
    CallMember, ListDiff, Membership as PortMembership, RoomKind as PortKind,
    RoomMarks, RoomPrivacy as PortPrivacy, RoomSummary, RoomTag as PortTag, UnreadCounts,
    apply_diffs,
};
use photon_api::calls::CallVm;
use photon_api::capabilities::{CanEditRoom, CanModerate};
use photon_api::navigation::{
    NavVm, RailEntry, RailItem, RoomFilter, RoomSection, RoomSort, RoomStep, SwitcherVm, Visit,
};
use photon_api::people::PeopleVm;
use photon_api::ringing::CallKind;
use photon_api::rooms::{
    Activity, CallPerson, InviterVm, Membership, NewRoom, RoomKind, RoomOpenState, RoomRow, RoomsFailure,
    RoomsVm, UnreadBadge,
};
use photon_api::room_menu::RoomTag;
use photon_api::sounds::SoundId;
use photon_api::timeline::NotificationKind;
use photon_api::timeline::NotificationVm;
use photon_api::{Observable, ObservableList, RoomId, UserId};

use photon_api::rooms::RoomsApi;
use photon_api::session::{BoxFuture, Session, SignedIn};
use tracing::Instrument;

use crate::client_port::{ClientPortError, RoomsPort};
use crate::client_port::DirectFilesPort;
use crate::listed_room::ListedRoom;
use crate::navigation;
use crate::notice_words;
use crate::notifications::NotificationWatch;
use crate::rail::unread_everywhere;
use crate::room_habits::Likely;
use crate::sections::unfolded;
use crate::settings::sections::appearance;
use crate::settings::sections::notifications::NotificationPrefs;
use crate::tray::TrayShared;
use crate::visits::Visits;
use crate::{Core, request_ui_wake};

/// How the user has the room list show. It is theirs, so it stays at sign-out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Arrangement {
    pub filter: RoomFilter,
    pub sort: RoomSort,
    pub favourites_everywhere: bool,
    /// The sections whose rooms are folded away.
    pub folded: BTreeSet<RoomSection>,
    /// The user hid the rail, so the list shows every chat.
    pub rail_hidden: bool,
}

/// How many spaces over a room its emoji are taken from.
const MOST_SPACES: usize = 5;

#[derive(Debug, Default)]
struct State {
    rooms: Vec<ListedRoom>,
    vm: RoomsVm,
    /// The rooms as last seen for notifications; cleared with the rest at sign-out, so the
    /// next account's first list only sets the baseline.
    watch: NotificationWatch,
    /// Which `open_room` request is the newest. Only its answer may write `vm.open`; it
    /// survives [`RoomsShared::clear`], so a request from before a sign-out stays stale.
    open_seq: u64,
    /// The rail entry whose rooms the list shows.
    shown: RailEntry,
    /// Which of them it shows, and how.
    how: Arrangement,
    /// A space just made, to show once the list has it.
    awaited: Option<RoomId>,
    /// The rooms of the calls that rang out since the room was last opened.
    missed: HashSet<String>,
    /// The threads with replies not read yet.
    unread_threads: UnreadThreads,
    /// The room of the running call, and the people in its list who are not in it.
    not_there: Option<(String, Vec<String>)>,
    /// The rooms opened since sign-in, to go back and forward through.
    visits: Visits,
}

impl State {
    /// An invite that is no longer listed (answered on another device) has nothing left to show.
    fn forget_gone_invite(&mut self) {
        let RoomOpenState::Invited { room } = &self.vm.open else {
            return;
        };
        if self.vm.loaded
            && !self
                .rooms
                .iter()
                .any(|summary| summary.room_id == room.as_str())
        {
            self.vm.open = RoomOpenState::Idle;
        }
    }
}

/// What the rooms service shares with the futures it hands out.
#[derive(Debug)]
pub struct RoomsShared {
    list: ObservableList<RoomRow>,
    vm: Observable<RoomsVm>,
    nav: Observable<NavVm>,
    tray: Arc<TrayShared>,
    state: Mutex<State>,
}

impl RoomsShared {
    pub fn new(tray: Arc<TrayShared>) -> Self {
        Self {
            tray,
            list: ObservableList::new(Vec::new(), request_ui_wake),
            vm: Observable::new(RoomsVm::default(), request_ui_wake),
            nav: Observable::new(NavVm::default(), request_ui_wake),
            state: Mutex::new(State::default()),
        }
    }

    pub const fn list(&self) -> &ObservableList<RoomRow> {
        &self.list
    }

    pub const fn vm(&self) -> &Observable<RoomsVm> {
        &self.vm
    }

    pub const fn nav(&self) -> &Observable<NavVm> {
        &self.nav
    }

    /// A call in `room` rang here and was not taken. The list says so until the room is
    /// opened; the room on screen says it in its timeline.
    pub fn call_missed(&self, room: &RoomId) {
        let mut state = self.lock();
        let on_screen = matches!(&state.vm.open, RoomOpenState::Open { room: open } if open == room);
        if !on_screen && state.missed.insert(room.to_string()) {
            self.publish_rooms(&mut state);
        }
    }

    /// `threads` are the ones with replies not read yet.
    pub fn show_unread_threads(&self, threads: UnreadThreads) {
        let mut state = self.lock();
        if state.unread_threads != threads {
            state.unread_threads = threads;
            self.publish_rooms(&mut state);
        }
        drop(state);
    }

    /// In the call of a room, these people are not there, whatever their memberships say.
    pub fn show_not_there(&self, not_there: Option<(String, Vec<String>)>) {
        let mut state = self.lock();
        if state.not_there != not_there {
            state.not_there = not_there;
            self.publish_rooms(&mut state);
        }
        drop(state);
    }

    /// The rooms the account is in that a message can link to, and their names: no direct
    /// chats, which nobody else could open, and no spaces.
    pub fn linkable(&self) -> Vec<(RoomId, Arc<str>)> {
        self.lock()
            .rooms
            .iter()
            .filter(|summary| {
                summary.membership == PortMembership::Joined && summary.kind == PortKind::Room
            })
            .map(|summary| {
                (
                    RoomId::new(summary.room_id.as_str()),
                    summary.display_name.trim().into(),
                )
            })
            .collect()
    }

    /// Whether the account is in `room`.
    pub fn is_joined(&self, room: &str) -> bool {
        self.lock().rooms.iter().any(|summary| {
            summary.room_id == room && summary.membership == PortMembership::Joined
        })
    }

    /// Whether `room` is encrypted, as far as is known.
    pub fn is_encrypted(&self, room: &str) -> bool {
        self.lock()
            .rooms
            .iter()
            .any(|summary| summary.room_id == room && summary.encrypted)
    }

    /// `room`, the joined spaces it is in, and those they are in: the nearest first, each once,
    /// and at most [`MOST_SPACES`] of them.
    pub fn with_spaces_over(&self, room: &RoomId) -> Vec<RoomId> {
        let state = self.lock();
        let mut found = vec![room.clone()];
        let mut at = 0_usize;
        while let Some(inner) = found.get(at).cloned() {
            at = at.saturating_add(1);
            for space in &state.rooms {
                let PortKind::Space { children } = &space.kind else {
                    continue;
                };
                if found.len() <= MOST_SPACES
                    && space.membership == PortMembership::Joined
                    && children.iter().any(|child| child == inner.as_str())
                    && !found.iter().any(|known| known.as_str() == space.room_id)
                {
                    found.push(RoomId::new(space.room_id.as_str()));
                }
            }
        }
        drop(state);
        found
    }

    /// Whether `room` is a direct chat.
    pub fn is_direct(&self, room: &str) -> bool {
        self.lock()
            .rooms
            .iter()
            .any(|summary| summary.room_id == room && matches!(summary.kind, PortKind::Direct))
    }

    /// What `room` is called in the room list, if it is there.
    pub fn name_of(&self, room: &str) -> Option<Arc<str>> {
        let rows = self.list.snapshot();
        let row = rows.iter().find(|row| row.id.as_str() == room);
        row.map(|row| Arc::clone(&row.name))
    }

    /// The user ids of the people in `room`'s call, as the room list has them.
    pub fn people_in_call(&self, room: &str) -> Vec<String> {
        self.lock()
            .rooms
            .iter()
            .find(|summary| summary.room_id == room)
            .map_or_default(|summary| {
                summary
                    .call
                    .iter()
                    .map(|member| member.user_id.clone())
                    .collect()
            })
    }

    /// Who a call that `me` starts in `room` rings: the name of a chat between two people,
    /// while nobody but `me` is in its call.
    pub fn rung_by_call(&self, room: &str, me: &str) -> Option<Arc<str>> {
        let alone = self.people_in_call(room).iter().all(|user| user == me);
        (alone && self.is_direct(room)).then(|| self.name_of(room)).flatten()
    }

    /// Show the rooms of `space`, now or once it is on the rail, unless another entry is picked
    /// first.
    pub fn show_space_once_listed(&self, space: RoomId) {
        let mut state = self.lock();
        state.awaited = Some(space);
        self.publish_nav(&self.list.snapshot(), &mut state);
        drop(state);
    }

    /// Show `entry`'s rooms, when it is on the rail.
    pub fn show_rail_entry(&self, entry: RailEntry) {
        let mut state = self.lock();
        let rows = self.list.snapshot();
        if !state.how.rail_hidden && navigation::on_rail(&rows, &entry) && state.shown != entry {
            state.shown = entry;
            state.awaited = None;
            self.publish_nav(&rows, &mut state);
        }
        drop(state);
    }

    /// Hide the rail and list every chat, or show the rail again on Home.
    pub fn hide_rail(&self, hidden: bool) {
        let mut state = self.lock();
        if state.how.rail_hidden != hidden {
            state.how.rail_hidden = hidden;
            state.shown = RailEntry::Home;
            state.awaited = None;
            self.publish_nav(&self.list.snapshot(), &mut state);
        }
        drop(state);
    }

    /// Show only the rooms `filter` lets through.
    pub fn filter(&self, filter: RoomFilter) {
        let mut state = self.lock();
        if state.how.filter != filter {
            state.how.filter = filter;
            self.publish_nav(&self.list.snapshot(), &mut state);
        }
        drop(state);
    }

    /// Order the list by `sort`.
    pub fn sort(&self, sort: RoomSort) {
        let mut state = self.lock();
        if state.how.sort != sort {
            state.how.sort = sort;
            self.publish_nav(&self.list.snapshot(), &mut state);
        }
        drop(state);
    }

    /// Show every favourite on Home and in each space, or only its own.
    pub fn favourites_everywhere(&self, everywhere: bool) {
        let mut state = self.lock();
        if state.how.favourites_everywhere != everywhere {
            state.how.favourites_everywhere = everywhere;
            self.publish_nav(&self.list.snapshot(), &mut state);
        }
        drop(state);
    }

    /// Fold `section` away, or show it again; the sections folded now.
    pub fn fold(&self, section: RoomSection, folded: bool) -> BTreeSet<RoomSection> {
        let mut state = self.lock();
        let changed = if folded {
            state.how.folded.insert(section)
        } else {
            state.how.folded.remove(&section)
        };
        if changed {
            self.publish_nav(&self.list.snapshot(), &mut state);
        }
        let folded = state.how.folded.clone();
        drop(state);
        folded
    }

    /// Show the list as `how` says.
    pub fn arrange(&self, how: Arrangement) {
        let mut state = self.lock();
        state.how = how;
        self.publish_nav(&self.list.snapshot(), &mut state);
        drop(state);
    }

    /// The room `step` leads to from the open one, among those listed.
    pub fn step_room(&self, step: RoomStep) -> Option<RoomId> {
        let state = self.lock();
        let rows = self.list.snapshot();
        let nav = self.nav.snapshot();
        // Going through the unread rooms finds one in a folded section too.
        let listed = match step {
            RoomStep::NextMention | RoomStep::NextUnread | RoomStep::PreviousUnread => {
                nav.visible.to_vec()
            }
            RoomStep::Next | RoomStep::Previous => unfolded(&nav.visible, &nav.sections),
        };
        navigation::stepped(
            &rows,
            &listed,
            navigation::open_room(&state.vm.open),
            step,
        )
    }

    /// The top-level spaces that hold `room`.
    pub fn spaces_of(&self, room: &RoomId) -> Vec<RailItem> {
        navigation::spaces_of(&self.list.snapshot(), &self.nav.snapshot().rail, room)
    }

    /// Go `visit` through the rooms opened since sign-in, passing over those not listed.
    pub fn visit_room(&self, visit: Visit) -> Option<RoomId> {
        let mut state = self.lock();
        let rows = self.list.snapshot();
        let State { visits, vm, .. } = &mut *state;
        let room = visits.step(visit, navigation::open_room(&vm.open), |room| {
            rows.iter().any(|row| row.id == *room)
        });
        drop(state);
        room
    }

    /// Call `with` with the list's rows and which rooms are encrypted.
    pub fn with_encrypted<T>(&self, with: impl FnOnce(crate::forward::Rooms<'_>) -> T) -> T {
        let encrypted: HashSet<String> = self
            .lock()
            .rooms
            .iter()
            .filter(|summary| summary.encrypted)
            .map(|summary| summary.room_id.clone())
            .collect();
        with(crate::forward::Rooms {
            rows: &self.list.snapshot(),
            encrypted: &encrypted,
        })
    }

    /// The switcher's rows for what was typed, marked where `call` is, and who was `found`.
    /// Equal matches go in the order of the habits in `likely`.
    pub fn switcher(
        &self,
        query: &str,
        call: &CallVm,
        found: &PeopleVm,
        mut likely: Likely,
    ) -> SwitcherVm {
        let state = self.lock();
        likely.open = navigation::open_room(&state.vm.open).cloned();
        likely.before = state.visits.before(likely.open.as_ref()).cloned();
        drop(state);
        navigation::switcher_of(&self.list.snapshot(), query, call, found, likely)
    }

    fn publish_nav(&self, rows: &[RoomRow], state: &mut State) {
        self.tray.unread(unread_everywhere(rows));
        let before = self.nav.snapshot();
        let awaited = state.awaited.clone().map(RailEntry::Space);
        if let Some(entry) = awaited.filter(|entry| navigation::on_rail(rows, entry)) {
            state.shown = entry;
            state.awaited = None;
        }
        // Reading a room takes it out of Unread, but not from under the pointer.
        let kept = navigation::open_room(&state.vm.open).filter(|open| {
            before.filter == state.how.filter
                && before.shown == state.shown
                && before.visible.contains(open)
        });
        let open = navigation::open_room(&state.vm.open);
        let loaded = state.vm.loaded;
        let nav = if state.how.rail_hidden {
            navigation::nav_without_rail(rows, &state.how, open, kept, loaded)
        } else {
            navigation::nav_of(rows, &mut state.shown, &state.how, open, kept, loaded)
        };
        if *before != nav {
            self.nav.publish(nav);
        }
    }

    /// How many messages the list counts unread in `room`; 0 when the room is not listed.
    pub fn unread_in(&self, room: &str) -> u64 {
        self.lock()
            .rooms
            .iter()
            .find(|summary| summary.room_id == room)
            .map_or(0, |summary| {
                summary.unread.messages.max(summary.unread.notifications)
            })
    }

    /// Whether the account may delete other people's messages in `room`; false when the room
    /// is not listed.
    pub fn redact_others_in(&self, room: &str) -> bool {
        self.lock()
            .rooms
            .iter()
            .find(|summary| summary.room_id == room)
            .is_some_and(|summary| summary.powers.redact_others)
    }

    /// Whether the account may remove and ban people in `room`; false when the room is not
    /// listed.
    pub fn moderate_in(&self, room: &str) -> bool {
        self.lock()
            .rooms
            .iter()
            .find(|summary| summary.room_id == room)
            .is_some_and(|summary| summary.powers.moderate)
    }

    /// Whether the account may mention `@room` in `room`; false when the room is not listed.
    pub fn notify_room_in(&self, room: &str) -> bool {
        self.lock()
            .rooms
            .iter()
            .find(|summary| summary.room_id == room)
            .is_some_and(|summary| summary.powers.notify_room)
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn edit_vm(&self, change: impl FnOnce(&mut RoomsVm)) {
        let mut state = self.lock();
        change(&mut state.vm);
        self.vm.publish(state.vm.clone());
    }

    fn edit_rooms(&self, change: impl FnOnce(&mut Vec<ListedRoom>) -> bool) {
        let mut state = self.lock();
        if change(&mut state.rooms) {
            self.publish_rooms(&mut state);
        }
    }

    /// Show the list as `state` holds it, and the rail over it.
    fn publish_rooms(&self, state: &mut State) {
        let mut rows = rows_of(&state.rooms, &state.missed, &state.unread_threads);
        if let Some((room, people)) = &state.not_there
            && let Some(row) = rows.iter_mut().find(|row| row.id.as_str() == room)
        {
            let there = |person: &&CallPerson| !people.iter().any(|id| id == person.user.as_str());
            row.call = row.call.iter().filter(there).cloned().collect();
        }
        self.publish_nav(&rows, state);
        self.list.reconcile(rows);
    }

    /// Forget every room and result, so the next account starts clean.
    pub fn clear(&self) {
        let mut state = self.lock();
        *state = State {
            open_seq: state.open_seq.saturating_add(1),
            how: std::mem::take(&mut state.how),
            ..State::default()
        };
        self.publish_rooms(&mut state);
        self.vm.publish(state.vm.clone());
    }

    pub fn list_failed(&self, failure: RoomsFailure) {
        self.edit_vm(|vm| vm.list_failure = Some(failure));
    }

    /// Apply every pending batch of `next`, and return what is new in a room other than the one
    /// the user is `reading`. The first list after a [`Self::clear`] only sets the baseline.
    pub fn poll(
        &self,
        mut next: impl FnMut() -> Option<Vec<ListDiff<RoomSummary>>>,
        reading: Option<&str>,
    ) -> Vec<NotificationVm> {
        let mut state = self.lock();
        let mut changed = false;
        let mut failure = None;
        while let Some(batch) = next() {
            let batch = batch.into_iter().map(|diff| diff.map(ListedRoom::new));
            match apply_diffs(&mut state.rooms, batch) {
                Ok(()) => {
                    changed = true;
                    state.vm.loaded = true;
                }
                Err(error) => {
                    tracing::warn!(%error, "room list diff did not fit; the list may be stale");
                    failure = Some(RoomsFailure::Failed {
                        operation: "Updating the room list",
                    });
                }
            }
        }
        if changed {
            self.publish_rooms(&mut state);
            state.forget_gone_invite();
        }
        if changed || failure.is_some() {
            if failure.is_some() {
                state.vm.list_failure = failure;
            }
            // Most syncs change a room and nothing here, and a GUI looks at all of it again.
            if *self.vm.snapshot() != state.vm {
                self.vm.publish(state.vm.clone());
            }
        }
        if !changed {
            return Vec::new();
        }
        let notices = {
            let State { rooms, watch, .. } = &mut *state;
            watch.observe(rooms.iter().map(|room| &**room), reading)
        };
        drop(state);
        notices
    }

    /// Start a request to open `room`: it is now the newest, and the state reads `Opening`, or
    /// `Invited` when the list shows the account invited (the second value).
    pub fn begin_open(&self, room: &RoomId) -> (u64, bool) {
        let mut state = self.lock();
        state.open_seq = state.open_seq.saturating_add(1);
        state.visits.opened(room);
        if state.missed.remove(room.as_str()) {
            self.publish_rooms(&mut state);
        }
        state.vm.inviter = None;
        let invited = state.rooms.iter().any(|summary| {
            summary.room_id == room.as_str() && summary.membership == PortMembership::Invited
        });
        state.vm.open = if invited {
            RoomOpenState::Invited { room: room.clone() }
        } else {
            RoomOpenState::Opening { room: room.clone() }
        };
        self.vm.publish(state.vm.clone());
        // The open room shows in a folded section too.
        if !state.how.folded.is_empty() {
            self.publish_nav(&self.list.snapshot(), &mut state);
        }
        (state.open_seq, invited)
    }

    /// Say who sent the invite that request `seq` opened, and which of the rooms
    /// shared with them the list knows. Nothing when another room was opened or the invite answered since.
    fn invited_by(&self, seq: u64, who: Inviter) {
        let mut state = self.lock();
        if state.open_seq != seq || !matches!(state.vm.open, RoomOpenState::Invited { .. }) {
            return;
        }
        let both_in = || {
            state
                .rooms
                .iter()
                .filter(|room| who.shared.contains(&room.room_id))
        };
        let chat = both_in().any(|room| room.kind == PortKind::Direct);
        let names = both_in()
            .filter(|room| room.kind != PortKind::Direct)
            .map(|room| Arc::from(room.display_name.as_str()))
            .collect();
        state.vm.inviter = Some(InviterVm {
            user: UserId::new(who.user_id),
            name: who.name.map(Arc::from),
            message: who.message.map(Arc::from),
            chat,
            shared: names,
        });
        self.vm.publish(state.vm.clone());
    }

    /// Record how request `seq` ended, unless a newer request replaced it, or the port
    /// dropped it for one ([`RoomsFailure::Superseded`]): that one reports next.
    pub fn end_open(&self, seq: u64, room: &RoomId, result: &Result<RoomId, RoomsFailure>) {
        let mut state = self.lock();
        if state.open_seq != seq || matches!(result, Err(RoomsFailure::Superseded)) {
            return;
        }
        state.vm.open = match result {
            Ok(opened) => RoomOpenState::Open {
                room: opened.clone(),
            },
            Err(failure) => RoomOpenState::Failed {
                room: room.clone(),
                failure: failure.clone(),
            },
        };
        self.vm.publish(state.vm.clone());
    }

    /// Replace any running open request with a failure that never reached the port.
    fn reject_open(&self, room: RoomId, failure: RoomsFailure) {
        let mut state = self.lock();
        state.open_seq = state.open_seq.saturating_add(1);
        state.vm.open = RoomOpenState::Failed { room, failure };
        self.vm.publish(state.vm.clone());
    }

    /// Mark one request of the user as running. `false` when one already is.
    pub fn begin(&self, pick: fn(&mut RoomsVm) -> &mut Activity) -> bool {
        let mut state = self.lock();
        let activity = pick(&mut state.vm);
        if activity.busy {
            return false;
        }
        *activity = Activity {
            busy: true,
            ..Activity::default()
        };
        self.vm.publish(state.vm.clone());
        true
    }

    /// Record how the request marked by [`Self::begin`] ended.
    pub fn end(
        &self,
        pick: fn(&mut RoomsVm) -> &mut Activity,
        result: &Result<RoomId, RoomsFailure>,
    ) {
        self.edit_vm(|vm| {
            let activity = pick(vm);
            activity.busy = false;
            match result {
                Ok(room) => activity.done = Some(room.clone()),
                Err(failure) => activity.failure = Some(failure.clone()),
            }
        });
    }

    /// Turning down every invite from one person ended.
    pub fn end_refusal(&self, failure: Option<RoomsFailure>) {
        self.edit_vm(|vm| {
            vm.invite.busy = false;
            vm.invite.failure = failure;
        });
    }

    pub fn begin_invite(&self, accepting: bool) -> bool {
        let mut state = self.lock();
        if state.vm.invite.busy {
            return false;
        }
        state.vm.invite = photon_api::rooms::InviteActivity {
            busy: true,
            accepting,
            failure: None,
        };
        self.vm.publish(state.vm.clone());
        true
    }

    pub fn end_invite(&self, room: &RoomId, accepted: bool, result: &Result<(), RoomsFailure>) {
        if accepted && result.is_ok() {
            // The list reports the join on a later sync; until then the room would still
            // read as invited and open as an invite again.
            self.edit_rooms(|rooms| {
                rooms
                    .iter_mut()
                    .find(|summary| summary.room_id == room.as_str())
                    .is_some_and(|summary| {
                        summary.membership = PortMembership::Joined;
                        true
                    })
            });
        }
        self.edit_vm(|vm| {
            vm.invite.busy = false;
            vm.invite.failure = result.as_ref().err().cloned();
            // The invite card closes once the invite is turned down.
            if !accepted
                && result.is_ok()
                && matches!(&vm.open, RoomOpenState::Invited { room: open } if open == room)
            {
                vm.open = RoomOpenState::Idle;
            }
        });
    }

    /// The other rooms of the spaces `room` is in, or of the space it is, where the account may
    /// ban people. The spaces themselves count too.
    pub fn moderated_beside(&self, room: &RoomId) -> Vec<RoomId> {
        let state = self.lock();
        let mut beside: HashSet<&str> = HashSet::new();
        for space in &state.rooms {
            let PortKind::Space { children } = &space.kind else {
                continue;
            };
            let holds = children.iter().any(|child| child == room.as_str());
            if space.membership == PortMembership::Joined && (holds || space.room_id == room.as_str()) {
                beside.insert(&space.room_id);
                beside.extend(children.iter().map(String::as_str));
            }
        }
        let rooms = state
            .rooms
            .iter()
            .filter(|summary| {
                summary.room_id != room.as_str()
                    && summary.membership == PortMembership::Joined
                    && summary.powers.moderate
                    && beside.contains(summary.room_id.as_str())
            })
            .map(|summary| RoomId::new(summary.room_id.as_str()))
            .collect();
        drop(state);
        rooms
    }

    /// Show what the account just set about `room`, before a sync reports it.
    pub fn mark(&self, room: &RoomId, change: impl FnOnce(&mut RoomMarks)) {
        self.edit_rooms(|rooms| {
            rooms
                .iter_mut()
                .find(|summary| summary.room_id == room.as_str())
                .is_some_and(|summary| {
                    change(&mut summary.marks);
                    true
                })
        });
    }

    /// The account left `room`: it goes from the list now, not when a later sync says so, and
    /// it is not the open room any more.
    pub fn left(&self, room: &RoomId) {
        // The row stays in `rooms`, marked, because the port's next diffs count on its place.
        self.edit_rooms(|rooms| {
            rooms
                .iter_mut()
                .find(|summary| summary.room_id == room.as_str())
                .is_some_and(|summary| {
                    summary.membership = PortMembership::Left;
                    true
                })
        });
        let mut state = self.lock();
        if navigation::open_room(&state.vm.open) == Some(room) {
            // A request to open it may still run; its answer is stale now.
            state.open_seq = state.open_seq.saturating_add(1);
            state.vm.open = RoomOpenState::Idle;
            self.vm.publish(state.vm.clone());
        }
    }

    /// No room is open any more: the one that was, if any.
    pub fn close_open(&self) -> Option<RoomId> {
        let mut state = self.lock();
        let room = navigation::open_room(&state.vm.open)?.clone();
        // A request to open it may still run; its answer is stale now.
        state.open_seq = state.open_seq.saturating_add(1);
        state.vm.open = RoomOpenState::Idle;
        self.vm.publish(state.vm.clone());
        drop(state);
        Some(room)
    }

    pub fn forget_dialog_results(&self) {
        self.edit_vm(|vm| {
            vm.create = Activity::default();
            vm.start_dm = Activity::default();
        });
    }

    pub fn forget_invite_failure(&self) {
        self.edit_vm(|vm| vm.invite.failure = None);
    }
}

fn rows_of(
    rooms: &[ListedRoom],
    missed: &HashSet<String>,
    threads: &UnreadThreads,
) -> Vec<RoomRow> {
    let mut listed: Vec<&ListedRoom> = rooms
        .iter()
        .filter(|summary| summary.membership != PortMembership::Left)
        .collect();
    // Stable, so rooms kept alike stay in the port's order, newest first.
    listed.sort_by_key(|summary| match summary.marks.tag {
        PortTag::Favourite => 0,
        PortTag::None => 1,
        PortTag::LowPriority => 2,
    });
    listed
        .into_iter()
        .map(|summary| {
            let row = summary.row();
            let threads = threads.get(&summary.room_id).map_or(0, BTreeSet::len);
            RoomRow {
                missed_call: missed.contains(&summary.room_id),
                replaced: is_replaced(rooms, summary),
                unread: match row.unread {
                    UnreadBadge::None if threads > 0 => UnreadBadge::Dot,
                    badge => badge,
                },
                unread_threads: u32::try_from(threads).unwrap_or(u32::MAX),
                ..row.clone()
            }
        })
        .collect()
}

/// Whether the account is in the room that took the place of `old`. Both rooms must say so, or
/// anyone who may upgrade one room could hide it behind an unrelated one.
fn is_replaced(rooms: &[ListedRoom], old: &RoomSummary) -> bool {
    old.versions.after.as_ref().is_some_and(|after| {
        rooms.iter().any(|new| {
            new.room_id == *after
                && new.membership == PortMembership::Joined
                && new.versions.before.as_ref() == Some(&old.room_id)
        })
    })
}

/// The most of a room's topic that a row keeps: more than a line over the chat holds.
const TOPIC_CHARS: usize = 300;

/// The start of `topic` with its line breaks and runs of spaces as one space each, or `None`
/// when it is blank.
fn on_one_line(topic: &str) -> Option<Arc<str>> {
    // A topic can be as long as an event: stop once there are words enough.
    let start: String = topic.trim_start().chars().take(TOPIC_CHARS).collect();
    let line = start.split_whitespace().collect::<Vec<_>>().join(" ");
    (!line.is_empty()).then(|| Arc::from(line))
}

/// The row the list shows for `summary`; public to tests that need a row as the core would show
/// it.
pub fn row_of(summary: &RoomSummary) -> RoomRow {
    RoomRow {
        id: RoomId::new(summary.room_id.as_str()),
        name: Arc::from(summary.display_name.as_str()),
        membership: match summary.membership {
            PortMembership::Joined => Membership::Joined,
            PortMembership::Invited => Membership::Invited,
            PortMembership::Left => Membership::Left,
        },
        kind: match &summary.kind {
            PortKind::Room => RoomKind::Room,
            PortKind::Direct => RoomKind::Direct,
            PortKind::Space { children } => RoomKind::Space {
                children: children.iter().map(|id| RoomId::new(id.as_str())).collect(),
            },
        },
        unread: match badge_of(summary.unread) {
            UnreadBadge::None if summary.marks.unread => UnreadBadge::Dot,
            badge => badge,
        },
        mentions: saturate(summary.unread.highlights),
        unread_threads: 0,
        tag: match summary.marks.tag {
            PortTag::None => RoomTag::None,
            PortTag::Favourite => RoomTag::Favourite,
            PortTag::LowPriority => RoomTag::LowPriority,
        },
        archived: summary.marks.archived,
        own_section: summary.marks.own_section.as_deref().map(Arc::from),
        place: summary.marks.place,
        space_order: summary.marks.space_order.as_deref().map(Arc::from),
        topic: summary.topic.as_deref().and_then(on_one_line),
        avatar: summary.avatar.as_ref().map(|media| Arc::from(media.key())),
        call: summary.call.iter().map(person_of).collect(),
        call_kind: match summary.call_intent {
            CallIntent::Audio => Some(CallKind::Voice),
            CallIntent::Video => Some(CallKind::Video),
            CallIntent::Unspecified => None,
        },
        missed_call: false,
        replaced: false,
        moderate: summary.powers.moderate.then(CanModerate::granted),
        edit_room: summary.powers.edit_room.then(CanEditRoom::granted),
        public: summary.public,
    }
}

/// A room member as the views show them.
pub fn person_of(member: &CallMember) -> CallPerson {
    let name = member.display_name.as_deref().unwrap_or_else(|| {
        let id = member.user_id.trim_start_matches('@');
        id.split_once(':').map_or(id, |(local, _)| local)
    });
    CallPerson {
        user: UserId::new(member.user_id.as_str()),
        name: Arc::from(name),
        avatar: member.avatar.as_ref().map(|media| Arc::from(media.key())),
    }
}

fn saturate(count: u64) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

fn badge_of(unread: UnreadCounts) -> UnreadBadge {
    if unread.notifications > 0 {
        UnreadBadge::Count(saturate(unread.notifications))
    } else if unread.is_unread() {
        UnreadBadge::Dot
    } else {
        UnreadBadge::None
    }
}

/// `tag` as the port names it.
pub const fn port_tag(tag: RoomTag) -> PortTag {
    match tag {
        RoomTag::None => PortTag::None,
        RoomTag::Favourite => PortTag::Favourite,
        RoomTag::LowPriority => PortTag::LowPriority,
    }
}

/// Name the cause of `error` for a GUI. `operation` stands for the causes with no name of
/// their own.
pub fn failure_of(error: &ClientPortError, operation: &'static str) -> RoomsFailure {
    tracing::warn!(%error, cause = ?error.source(), operation, "rooms request failed");
    match error {
        ClientPortError::InvalidUserId { user_id } => RoomsFailure::InvalidUserId {
            user_id: user_id.clone(),
        },
        ClientPortError::OwnUserId => RoomsFailure::OwnUserId,
        ClientPortError::UnknownRoom { room_id } => RoomsFailure::UnknownRoom {
            room_id: room_id.clone(),
        },
        ClientPortError::NotSignedIn => RoomsFailure::NotSignedIn,
        ClientPortError::SessionEnded => RoomsFailure::SessionEnded,
        ClientPortError::Superseded => RoomsFailure::Superseded,
        ClientPortError::Unsupported { operation } => RoomsFailure::Unsupported { operation },
        ClientPortError::Failed { operation, .. } => RoomsFailure::Failed { operation },
        _ => RoomsFailure::Failed { operation },
    }
}

pub fn port_room(room: NewRoom) -> photon_client::NewRoom {
    photon_client::NewRoom {
        name: room.name,
        topic: room.topic,
        privacy: match room.privacy {
            photon_api::rooms::RoomPrivacy::Private => PortPrivacy::Private,
            photon_api::rooms::RoomPrivacy::Public => PortPrivacy::Public,
        },
        invite: room.invite,
    }
}

/// The dialog's room with its text trimmed, or why it cannot be asked for: a blank name.
pub fn checked_room(room: NewRoom) -> Result<NewRoom, RoomsFailure> {
    let name = room.name.trim();
    if name.is_empty() {
        return Err(RoomsFailure::MissingName);
    }
    Ok(NewRoom {
        name: name.to_owned(),
        topic: room.topic.trim().to_owned(),
        ..room
    })
}

/// The dialog's user id trimmed, or why it cannot be asked for: it is blank. The port checks
/// the id's shape.
fn checked_user(user_id: &str) -> Result<String, RoomsFailure> {
    let user_id = user_id.trim();
    if user_id.is_empty() {
        return Err(RoomsFailure::MissingUserId);
    }
    Ok(user_id.to_owned())
}

/// Report how `attempt` to open a direct chat ends, or why it never started.
fn dm_started(
    shared: Arc<RoomsShared>,
    attempt: Result<BoxFuture<Result<String, ClientPortError>>, RoomsFailure>,
) -> BoxFuture<Result<RoomId, RoomsFailure>> {
    let attempt = match attempt {
        Ok(attempt) => attempt,
        Err(failure) => {
            tracing::info!(%failure, "direct message not started");
            return refused(&shared, |vm| &mut vm.start_dm, failure);
        }
    };
    Box::pin(
        async move {
            let result = attempt
                .await
                .map(RoomId::new)
                .map_err(|error| failure_of(&error, "Starting the direct message"));
            if let Ok(room) = &result {
                tracing::info!(%room, "direct message opened");
            }
            shared.end(|vm| &mut vm.start_dm, &result);
            result
        }
        .instrument(tracing::info_span!("rooms.start_dm")),
    )
}

/// End the activity `pick` chooses, begun a moment ago, with `failure`, never asking the port.
pub fn refused(
    shared: &RoomsShared,
    pick: fn(&mut RoomsVm) -> &mut Activity,
    failure: RoomsFailure,
) -> BoxFuture<Result<RoomId, RoomsFailure>> {
    let result = Err(failure);
    shared.end(pick, &result);
    Box::pin(std::future::ready(result))
}

/// Text that names a room: `!local:server`.
pub fn parse_room_id(text: &str) -> Result<RoomId, RoomsFailure> {
    let named = text
        .strip_prefix('!')
        .and_then(|rest| rest.split_once(':'))
        .is_some_and(|(local, server)| !local.is_empty() && !server.is_empty());
    if named {
        Ok(RoomId::new(text))
    } else {
        Err(RoomsFailure::UnknownRoom {
            room_id: text.to_owned(),
        })
    }
}

impl<P: RoomsPort> Core<P> {
    /// Notify of `notices`, those about messages with who wrote what once that is known.
    fn tell(&self, notices: Vec<NotificationVm>, reading: Option<&str>) {
        let now = web_time::Instant::now();
        let words = notice_words::wanted(&self.settings);
        let tell_ready = || {
            let take = |room: &str, mention| self.port.notified_words(room, mention);
            for notice in self.notice_words.release(now, reading, &self.settings, take) {
                self.events.notify(notice);
            }
        };
        tell_ready();
        let mut holds = false;
        for notice in notices {
            let about_messages = matches!(
                notice.kind,
                NotificationKind::Mention | NotificationKind::Messages(_)
            );
            if words && about_messages {
                self.notice_words.hold(notice, now);
                tell_ready();
                holds = true;
            } else {
                self.events.notify(notice);
            }
        }
        if holds {
            // The message wakes the UI as it is heard. This is for one that never is.
            self.calls.spawn(Box::pin(async {
                crate::runtime::sleep(notice_words::WAIT).await;
                request_ui_wake();
            }));
        }
    }

    /// Tell of the reactions to the user's messages since the last call, if they want that:
    /// not of one in the room they are `reading`, where it shows.
    fn tell_reactions(&self, reading: Option<&str>) {
        while let Some(reacted) = self.port.poll_reacted() {
            let prefs = self.settings.value::<NotificationPrefs>();
            if !prefs.unwrap_or_default().reactions || reading == Some(reacted.room_id.as_str()) {
                continue;
            }
            let Some(room) = self.rooms.name_of(&reacted.room_id) else {
                continue;
            };
            self.events.notify(self.reacted.heard(reacted, &room));
        }
    }
}

impl<P: DirectFilesPort + RoomsPort> RoomsApi for Core<P> {
    fn room_list(&self) -> &ObservableList<RoomRow> {
        self.rooms.list()
    }

    fn rooms(&self) -> &Observable<RoomsVm> {
        self.rooms.vm()
    }

    fn parse_room_id(&self, text: &str) -> Result<RoomId, RoomsFailure> {
        parse_room_id(text)
    }

    fn forget_dialog_results(&self) {
        self.rooms.forget_dialog_results();
    }

    fn forget_invite_failure(&self) {
        self.rooms.forget_invite_failure();
    }

    fn start_room_list(&self, _: &Session<SignedIn>) -> BoxFuture<Result<(), RoomsFailure>> {
        let shared = Arc::clone(&self.rooms);
        let attempt = self.port.start_room_list();
        Box::pin(
            async move {
                attempt.await.map_err(|error| {
                    let failure = failure_of(&error, "Opening the room list");
                    shared.list_failed(failure.clone());
                    failure
                })
            }
            .instrument(tracing::info_span!("rooms.start_list")),
        )
    }

    fn poll_room_list(&self, _: &Session<SignedIn>) {
        while let Some(threads) = self.port.poll_unread_threads() {
            self.rooms.show_unread_threads(threads);
        }
        self.rooms.show_not_there(self.calls.not_there());
        let reading = self.reading();
        let notices = self
            .rooms
            .poll(|| self.port.poll_room_list(), reading.as_deref());
        let heard = notices.iter().any(|notice| self.events.is_heard(notice));
        self.tell(notices, reading.as_deref());
        // However many messages came in at once, one sound.
        if heard {
            self.events.play(SoundId::Mention);
        }
        self.tell_reactions(reading.as_deref());
        self.tell_removals();
        self.hear_of_direct_files();
    }

    fn open_room(
        &self,
        _: &Session<SignedIn>,
        room: RoomId,
    ) -> BoxFuture<Result<RoomId, RoomsFailure>> {
        let shared = Arc::clone(&self.rooms);
        self.note_opening(&room);
        let (seq, invited) = shared.begin_open(&room);
        let span = tracing::info_span!("rooms.open", %room, invited);
        if invited {
            let read = self.port.inviter(room.to_string());
            return Box::pin(
                async move {
                    match read.await {
                        Ok(Some(who)) => shared.invited_by(seq, who),
                        Ok(None) => {}
                        Err(error) => {
                            tracing::warn!(%error, "who sent the invite was not read");
                        }
                    }
                    Ok(room)
                }
                .instrument(span),
            );
        }
        // Who is in the room's call is wanted while it opens: the call button shows by then.
        self.calls.follow_room(Some(&room));
        let calls = Arc::clone(&self.calls);
        self.port
            .show_replies_in_rooms(appearance::shows_replies(&self.settings));
        let attempt = self.port.open_room(room.to_string());
        let asked_at = web_time::Instant::now();
        Box::pin(
            async move {
                let result = attempt
                    .await
                    .map(|opened| RoomId::new(opened.room_id))
                    .map_err(|error| failure_of(&error, "Opening the room"));
                let elapsed_ms = asked_at.elapsed().as_millis();
                match &result {
                    // A startup milestone: how long the room took to give its timeline.
                    Ok(_) => tracing::info!(%room, elapsed_ms, "room opened"),
                    Err(RoomsFailure::Superseded) => {}
                    Err(failure) => tracing::warn!(%failure, %room, elapsed_ms, "room not opened"),
                }
                shared.end_open(seq, &room, &result);
                if matches!(&result, Err(failure) if *failure != RoomsFailure::Superseded) {
                    calls.forget_room(&room);
                }
                result
            }
            .instrument(span),
        )
    }

    fn reject_open_room(&self, room: &str, failure: RoomsFailure) {
        tracing::warn!(%failure, room, "room not opened");
        self.rooms.reject_open(RoomId::new(room), failure);
    }

    fn create_room(
        &self,
        _: &Session<SignedIn>,
        room: NewRoom,
    ) -> BoxFuture<Result<RoomId, RoomsFailure>> {
        let shared = Arc::clone(&self.rooms);
        if !shared.begin(|vm| &mut vm.create) {
            return Box::pin(std::future::ready(Err(RoomsFailure::Busy)));
        }
        let room = match checked_room(room) {
            Ok(room) => room,
            Err(failure) => {
                tracing::info!(%failure, "room not created");
                return refused(&shared, |vm| &mut vm.create, failure);
            }
        };
        let attempt = self.port.create_room(port_room(room));
        Box::pin(
            async move {
                let result = attempt
                    .await
                    .map(RoomId::new)
                    .map_err(|error| failure_of(&error, "Creating the room"));
                if let Ok(room) = &result {
                    tracing::info!(%room, "room created");
                }
                shared.end(|vm| &mut vm.create, &result);
                result
            }
            .instrument(tracing::info_span!("rooms.create")),
        )
    }

    fn start_dm(
        &self,
        _: &Session<SignedIn>,
        user_id: String,
    ) -> BoxFuture<Result<RoomId, RoomsFailure>> {
        let shared = Arc::clone(&self.rooms);
        if !shared.begin(|vm| &mut vm.start_dm) {
            return Box::pin(std::future::ready(Err(RoomsFailure::Busy)));
        }
        let attempt = checked_user(&user_id).map(|user_id| self.port.start_dm(user_id));
        dm_started(shared, attempt)
    }

    fn start_group_dm(
        &self,
        _: &Session<SignedIn>,
        user_ids: Vec<String>,
    ) -> BoxFuture<Result<RoomId, RoomsFailure>> {
        let shared = Arc::clone(&self.rooms);
        if !shared.begin(|vm| &mut vm.start_dm) {
            return Box::pin(std::future::ready(Err(RoomsFailure::Busy)));
        }
        let user_ids: Result<BTreeSet<String>, _> =
            user_ids.iter().map(|user_id| checked_user(user_id)).collect();
        let attempt = user_ids.and_then(|user_ids| {
            let mut user_ids: Vec<String> = user_ids.into_iter().collect();
            match user_ids.len() {
                0 => Err(RoomsFailure::MissingUserId),
                1 => Ok(self.port.start_dm(user_ids.remove(0))),
                _ => Ok(self.port.start_group_dm(user_ids)),
            }
        });
        dm_started(shared, attempt)
    }

    fn answer_invite(
        &self,
        _: &Session<SignedIn>,
        room: RoomId,
        accept: bool,
    ) -> BoxFuture<Result<(), RoomsFailure>> {
        let shared = Arc::clone(&self.rooms);
        if !shared.begin_invite(accept) {
            return Box::pin(std::future::ready(Err(RoomsFailure::Busy)));
        }
        let attempt = if accept {
            self.port.accept_invite(room.to_string())
        } else {
            self.port.decline_invite(room.to_string())
        };
        let span = tracing::info_span!("rooms.answer_invite", %room, accept);
        Box::pin(
            async move {
                let result = attempt.await.map_err(|error| {
                    failure_of(
                        &error,
                        if accept {
                            "Accepting the invite"
                        } else {
                            "Declining the invite"
                        },
                    )
                });
                shared.end_invite(&room, accept, &result);
                result
            }
            .instrument(span),
        )
    }
}

#[cfg(test)]
mod tests {
    use photon_api::rooms::{NewRoom, RoomPrivacy, RoomsFailure};

    use super::{checked_room, checked_user};

    #[test]
    fn a_checked_room_is_trimmed_and_keeps_the_rest() {
        let room = NewRoom {
            name: "  Plans \t".to_owned(),
            topic: "\n Next steps ".to_owned(),
            privacy: RoomPrivacy::Public,
            invite: vec!["@a:example.org".to_owned()],
        };

        assert_eq!(
            checked_room(room),
            Ok(NewRoom {
                name: "Plans".to_owned(),
                topic: "Next steps".to_owned(),
                privacy: RoomPrivacy::Public,
                invite: vec!["@a:example.org".to_owned()],
            })
        );
    }

    #[test]
    fn a_blank_name_or_user_is_refused() {
        let blank = NewRoom {
            name: " \t".to_owned(),
            ..NewRoom::default()
        };
        assert_eq!(checked_room(blank), Err(RoomsFailure::MissingName));
        assert_eq!(checked_user(" "), Err(RoomsFailure::MissingUserId));
        assert_eq!(checked_user(" @a:b "), Ok("@a:b".to_owned()));
    }
}
