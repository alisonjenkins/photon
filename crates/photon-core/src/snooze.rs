//! Snoozing: notifications held back until a time, everywhere or for one room.
//!
//! A snooze is this device's own: the homeserver's push rules know no end time, and a phone
//! still notifying is often the point. Nothing waits for its end. It is compared with the
//! clock when there is a notice to hold back, and over it counts for nothing.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use photon_api::RoomId;
use photon_api::room_menu::Snooze;
use photon_api::settings::{Edit, Row, SettingsEditError};
use photon_api::timeline::{NotificationKind, NotificationVm};
use photon_text::tr;
use serde::{Deserialize, Serialize};

use crate::local_time::Clock;
use crate::runtime::unix_now_ms;
use crate::settings::sections::notifications::PAGE;
use crate::settings::sections::time::TimePrefs;
use crate::settings::{Setting, SettingsService};

/// The row above the notifications page's own.
const ROW: &str = "snooze";
const HOUR_ACTION: &str = "snooze-hour";
const EIGHT_HOURS_ACTION: &str = "snooze-eight-hours";
const TOMORROW_ACTION: &str = "snooze-tomorrow";
const END_ACTION: &str = "snooze-end";

const MINUTE_MS: u64 = 60_000;
/// The minute of the day that "until tomorrow" ends at: 08:00.
const MORNING: u16 = 8 * 60;
const DAY: u16 = 24 * 60;

/// When each snooze ends, in milliseconds since the Unix epoch.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Snoozes {
    everywhere: Option<u64>,
    rooms: BTreeMap<String, u64>,
}

impl Setting for Snoozes {
    const KEY: &'static str = "snooze";
}

struct State {
    settings: Arc<SettingsService>,
    now: fn() -> u64,
}

impl State {
    fn kept(&self) -> Snoozes {
        self.settings.value().unwrap_or_default()
    }

    /// Keeps `snoozes` without those that are over.
    fn keep(&self, mut snoozes: Snoozes) {
        let now = (self.now)();
        snoozes.everywhere = snoozes.everywhere.filter(|end| now < *end);
        snoozes.rooms.retain(|_, end| now < *end);
        // One that can't be written holds until Photon stops; the service logs why.
        let _ = self.settings.set(&snoozes);
    }

    fn clock(&self) -> Clock {
        self.settings
            .value::<TimePrefs>()
            .unwrap_or_default()
            .clock()
    }

    /// When a snooze that starts now ends.
    fn end_of(&self, snooze: Snooze) -> u64 {
        let now = (self.now)();
        let minutes = match snooze {
            Snooze::Hour => 60,
            Snooze::EightHours => 8 * 60,
            Snooze::Tomorrow => {
                let minute = self.clock().minute_of_day(now);
                // Always the next day's, also shortly after midnight.
                DAY.saturating_sub(minute).saturating_add(MORNING)
            }
        };
        now.saturating_add(u64::from(minutes).saturating_mul(MINUTE_MS))
    }

    /// `end` as the user's clock writes it, while it is still to come.
    fn until(&self, end: Option<u64>) -> Option<String> {
        let now = (self.now)();
        end.filter(|end| now < *end)
            .map(|end| self.clock().time(end))
    }
}

/// The snoozes, and the row of the notifications page that starts and ends the one for all.
pub struct Snoozer(Mutex<State>);

impl std::fmt::Debug for Snoozer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Snoozer").finish_non_exhaustive()
    }
}

impl Snoozer {
    pub(crate) fn new(settings: Arc<SettingsService>) -> Self {
        settings.keep::<Snoozes>();
        let snoozer = Self(Mutex::new(State {
            settings,
            now: unix_now_ms,
        }));
        snoozer.show();
        snoozer
    }

    pub(crate) fn use_settings(&self, settings: Arc<SettingsService>) {
        settings.keep::<Snoozes>();
        self.state().settings = settings;
        self.show();
    }

    pub(crate) fn use_wall_clock(&self, now: fn() -> u64) {
        self.state().now = now;
        self.show();
    }

    /// Whether everything is snoozed.
    pub(crate) fn everywhere(&self) -> bool {
        let state = self.state();
        state
            .kept()
            .everywhere
            .is_some_and(|end| (state.now)() < end)
    }

    /// Whether the room `notice` is about is snoozed and `notice` is one that waits for it:
    /// its messages. A call rings, and so does what is not the room's own doing.
    pub(crate) fn holds(&self, notice: &NotificationVm) -> bool {
        matches!(
            notice.kind,
            NotificationKind::Mention | NotificationKind::Messages(_)
        ) && self.room_until(&notice.room).is_some()
    }

    /// When the snooze of `room` ends, in words, while there is one.
    pub(crate) fn room_until(&self, room: &RoomId) -> Option<String> {
        let state = self.state();
        state.until(state.kept().rooms.get(room.as_str()).copied())
    }

    /// Snooze `room` from now, or end its snooze.
    pub(crate) fn set_room(&self, room: &RoomId, snooze: Option<Snooze>) {
        let state = self.state();
        let mut kept = state.kept();
        match snooze {
            Some(snooze) => kept
                .rooms
                .insert(room.as_str().to_owned(), state.end_of(snooze)),
            None => kept.rooms.remove(room.as_str()),
        };
        state.keep(kept);
        drop(state);
        tracing::info!(%room, ?snooze, "room snoozed");
    }

    /// Forget the rooms: their account signed out.
    pub(crate) fn forget_rooms(&self) {
        let state = self.state();
        let kept = state.kept();
        if !kept.rooms.is_empty() {
            state.keep(Snoozes {
                rooms: BTreeMap::new(),
                ..kept
            });
        }
    }

    /// Whether `row` of the notifications page is this one.
    pub(crate) fn takes(row: &str) -> bool {
        row == ROW
    }

    /// Start or end the snooze of everything.
    pub(crate) fn edit(&self, row: &str, edit: &Edit) -> Result<(), SettingsEditError> {
        let snooze = match edit {
            Edit::Action(HOUR_ACTION) => Some(Snooze::Hour),
            Edit::Action(EIGHT_HOURS_ACTION) => Some(Snooze::EightHours),
            Edit::Action(TOMORROW_ACTION) => Some(Snooze::Tomorrow),
            Edit::Action(END_ACTION) => None,
            _ => {
                return Err(SettingsEditError::UnknownRow {
                    page: PAGE.id.to_owned(),
                    row: row.to_owned(),
                });
            }
        };
        let state = self.state();
        state.keep(Snoozes {
            everywhere: snooze.map(|snooze| state.end_of(snooze)),
            ..state.kept()
        });
        drop(state);
        tracing::info!(?snooze, "notifications snoozed");
        self.show();
        Ok(())
    }

    /// Show the row as things stand now.
    pub(crate) fn show(&self) {
        let state = self.state();
        let row = state.until(state.kept().everywhere).map_or_else(
            || {
                Row::note(ROW, "Snooze notifications")
                    .hint(
                        "On this computer nothing pops up, and mentions and incoming calls make \
                         no sound. Messages still count as unread.",
                    )
                    .action(HOUR_ACTION, "1 hour")
                    .action(EIGHT_HOURS_ACTION, "8 hours")
                    .action(TOMORROW_ACTION, "Until tomorrow")
            },
            |until| {
                Row::note(ROW, tr!("Snoozed until {until}", until = until))
                    .hint("Nothing pops up, and mentions and incoming calls make no sound.")
                    .action(END_ACTION, "End now")
            },
        );
        state.settings.show_above(PAGE.id, "snooze", vec![row]);
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
