//! The rooms someone else removed the user from, served through `RemovedApi` (B99).

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use photon_api::removed::RemovedVm;
use photon_api::timeline::{NotificationKind, NotificationVm};
use photon_api::{Observable, RoomId};
use photon_client::Removed;
use photon_text::tr;

use crate::request_ui_wake;

/// The most notices kept.
const MOST: usize = 20;

#[derive(Debug, Default)]
struct State {
    notices: Vec<RemovedVm>,
    /// The removals told of already, by event id: sync can deliver one twice.
    told: Vec<String>,
}

#[derive(Debug)]
pub struct RemovedShared {
    vm: Observable<Vec<RemovedVm>>,
    state: Mutex<State>,
}

impl RemovedShared {
    pub fn new() -> Self {
        Self {
            vm: Observable::new(Vec::new(), request_ui_wake),
            state: Mutex::default(),
        }
    }

    pub const fn vm(&self) -> &Observable<Vec<RemovedVm>> {
        &self.vm
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keep a notice of `removed`, and return the notification about it; `None` when it was
    /// told of before.
    pub fn heard(&self, removed: Removed) -> Option<NotificationVm> {
        let mut state = self.state();
        if state.told.contains(&removed.event_id) {
            return None;
        }
        state.told.insert(0, removed.event_id);
        state.told.truncate(MOST);
        let room = RoomId::new(removed.room_id.as_str());
        let (line, body) = if removed.banned {
            let line = tr!("{by} banned you from {room}", by = removed.by, room = removed.room_name);
            (line, tr(BANNED))
        } else {
            let line = tr!("{by} removed you from {room}", by = removed.by, room = removed.room_name);
            (line, tr(REMOVED))
        };
        state.notices.retain(|notice| notice.room != room);
        state.notices.insert(
            0,
            RemovedVm {
                room: room.clone(),
                line: Arc::from(line),
                reason: removed.reason.map(Arc::from),
            },
        );
        state.notices.truncate(MOST);
        self.vm.publish(state.notices.clone());
        drop(state);
        Some(NotificationVm {
            room,
            title: removed.room_name,
            // Without the reason or a name: some desktops read the body as markup.
            body: body.to_owned(),
            kind: NotificationKind::Removed,
        })
    }

    /// Keep only the notices of the rooms that `keep` accepts.
    pub fn retain(&self, keep: impl Fn(&RoomId) -> bool) {
        let mut state = self.state();
        let before = state.notices.len();
        state.notices.retain(|notice| keep(&notice.room));
        if state.notices.len() != before {
            self.vm.publish(state.notices.clone());
        }
    }

    /// Forget everything, so the next account starts clean.
    pub fn clear(&self) {
        *self.state() = State::default();
        self.vm.publish(Vec::new());
    }
}

/// The body of the notification about a removal.
pub const REMOVED: &str = "You were removed from this room";
/// The body of the notification about a ban.
pub const BANNED: &str = "You were banned from this room";
