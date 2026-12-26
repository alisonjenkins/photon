//! Reminders about messages, served through `RemindersApi`.
//!
//! Signing out bumps a session number, so an answer for an account signed out is dropped.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

use photon_api::EventId;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::reminders::ReminderRow;
use photon_api::reminders::RemindersVm;
use photon_api::timeline::NotificationKind;
use photon_api::timeline::NotificationVm;
use photon_client::Reminder;
use photon_client::SavedRef;
use photon_text::tr;

use crate::local_time::Clock;
use crate::notifications::REMINDED;
use crate::request_ui_wake;
use crate::scheduled::times;
use crate::settings::sections::time::TimePrefs;

/// The reminders.
#[derive(Debug)]
pub struct RemindersShared {
    vm: Observable<RemindersVm>,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    session: u64,
    reminders: Vec<Reminder>,
    time: TimePrefs,
    /// The message last reminded of in each room, for a click on the notification.
    newest: HashMap<String, String>,
}

impl RemindersShared {
    #[must_use]
    pub fn new() -> Self {
        Self {
            vm: Observable::new(RemindersVm::default(), request_ui_wake),
            state: Mutex::default(),
        }
    }

    pub const fn vm(&self) -> &Observable<RemindersVm> {
        &self.vm
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Change the state with `change` and publish it.
    fn change(&self, change: impl FnOnce(&mut State)) {
        let mut state = self.state();
        change(&mut state);
        let clock = state.time.clock();
        let vm = RemindersVm {
            rows: state.reminders.iter().map(|one| row(one, &clock)).collect(),
        };
        // Published under the lock, so two changes cannot swap.
        if *self.vm.snapshot() != vm {
            self.vm.publish(vm);
        }
        drop(state);
    }

    /// The session work belongs to.
    pub fn session(&self) -> u64 {
        self.state().session
    }

    /// Tell times as `prefs` says from now on, in what is shown already too.
    pub fn use_time(&self, prefs: &TimePrefs) {
        self.change(|state| state.time.clone_from(prefs));
    }

    /// These are the reminders, as asked in `session`.
    pub fn known(&self, session: u64, reminders: Vec<Reminder>) {
        self.change(|state| {
            if state.session == session {
                state.reminders = reminders;
            }
        });
    }

    /// Only `saved` are still saved.
    pub fn keep_saved(&self, session: u64, saved: &[SavedRef]) {
        self.change(|state| {
            if state.session == session {
                state.reminders.retain(|one| saved.contains(&one.id));
            }
        });
    }

    /// When the next reminder is due.
    pub fn next(&self) -> Option<u64> {
        let state = self.state();
        let waiting = state.reminders.iter().filter(|one| !one.given);
        let next = waiting.map(|one| one.at).min();
        drop(state);
        next
    }

    /// When the reminder of `id` is to be given, if one still waits.
    pub fn waits(&self, id: &SavedRef) -> Option<u64> {
        let state = self.state();
        let waiting = state.reminders.iter().find(|one| !one.given && one.id == *id);
        let at = waiting.map(|one| one.at);
        drop(state);
        at
    }

    /// The reminders due at `now`.
    pub fn due(&self, now: u64) -> Vec<SavedRef> {
        let state = self.state();
        let due = state.reminders.iter().filter(|one| !one.given && one.at <= now);
        let due = due.map(|one| one.id.clone()).collect();
        drop(state);
        due
    }

    /// Those due at `now` are given, whether or not the homeserver knows it yet.
    pub fn were_given(&self, session: u64, now: u64) {
        self.change(|state| {
            if state.session == session {
                for one in state.reminders.iter_mut().filter(|one| one.at <= now) {
                    one.given = true;
                }
            }
        });
    }

    /// The notification about the message `id`, in the room called `room`.
    pub fn notice(&self, id: SavedRef, room: Option<&str>) -> NotificationVm {
        let notice = NotificationVm {
            room: RoomId::new(id.room_id.as_str()),
            title: room.map_or_else(
                || tr!("Reminder").to_owned(),
                |room| tr!("Reminder in {room}", room = room),
            ),
            body: tr(REMINDED).to_owned(),
            kind: NotificationKind::Reminder,
        };
        self.state().newest.insert(id.room_id, id.event_id);
        notice
    }

    /// The message last reminded of in `room`.
    pub fn message(&self, room: &str) -> Option<String> {
        self.state().newest.get(room).cloned()
    }

    /// The account signed out.
    pub fn clear(&self) {
        self.change(|state| {
            *state = State {
                session: state.session.wrapping_add(1),
                time: std::mem::take(&mut state.time),
                ..State::default()
            };
        });
    }
}

fn row(reminder: &Reminder, clock: &Clock) -> ReminderRow {
    let when = times::when(reminder.at, clock);
    let line = if reminder.given {
        tr!("You were reminded on {when}", when = when)
    } else {
        tr!("Reminder on {when}", when = when)
    };
    ReminderRow {
        event: EventId::new(reminder.id.event_id.as_str()),
        line: line.into(),
        waits: !reminder.given,
    }
}
