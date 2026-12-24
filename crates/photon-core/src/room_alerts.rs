//! How this device tells about each room: whether its notifications pop up, and when they make
//! a sound.
//!
//! This is this device's own, unlike which messages notify at all, which is a push rule. Only
//! the rooms that differ from the usual are kept.

use std::collections::BTreeMap;

use photon_api::RoomId;
use photon_api::room_notify::{AlertSound, RoomAlerts};
use photon_api::timeline::{NotificationKind, NotificationVm};
use serde::{Deserialize, Serialize};

use crate::settings::{Setting, SettingsService};

/// The rooms that differ from the usual.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AlertsByRoom {
    rooms: BTreeMap<String, Kept>,
}

/// [`RoomAlerts`] as the settings file has them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    pop_ups: bool,
    sound: String,
}

const MENTIONS: &str = "mentions";
const ALL: &str = "all";
const NEVER: &str = "never";

impl Default for Kept {
    fn default() -> Self {
        Self::from(RoomAlerts::default())
    }
}

impl From<RoomAlerts> for Kept {
    fn from(alerts: RoomAlerts) -> Self {
        let sound = match alerts.sound {
            AlertSound::Mentions => MENTIONS,
            AlertSound::All => ALL,
            AlertSound::Never => NEVER,
        };
        Self {
            pop_ups: alerts.pop_ups,
            sound: sound.to_owned(),
        }
    }
}

impl From<&Kept> for RoomAlerts {
    fn from(kept: &Kept) -> Self {
        Self {
            pop_ups: kept.pop_ups,
            sound: match kept.sound.as_str() {
                ALL => AlertSound::All,
                NEVER => AlertSound::Never,
                // Also what a later version wrote and this one does not know.
                _ => AlertSound::Mentions,
            },
        }
    }
}

impl Setting for AlertsByRoom {
    const KEY: &'static str = "room-alerts";
}

/// How `settings` say this device tells about `room`.
pub fn of(settings: &SettingsService, room: &RoomId) -> RoomAlerts {
    let kept = settings.value::<AlertsByRoom>().unwrap_or_default();
    kept.rooms
        .get(room.as_str())
        .map_or_else(RoomAlerts::default, RoomAlerts::from)
}

/// Tell about `room` as `alerts` say from now on.
pub fn set(settings: &SettingsService, room: &RoomId, alerts: RoomAlerts) {
    let mut kept = settings.value::<AlertsByRoom>().unwrap_or_default();
    if alerts == RoomAlerts::default() {
        kept.rooms.remove(room.as_str());
    } else {
        kept.rooms.insert(room.as_str().to_owned(), alerts.into());
    }
    // One that can't be written holds until Photon stops; the service logs why.
    let _ = settings.set(&kept);
    tracing::info!(%room, ?alerts, "room alerts changed");
}

/// Forget the rooms: their account signed out.
pub fn forget(settings: &SettingsService) {
    let kept = settings.value::<AlertsByRoom>().unwrap_or_default();
    if !kept.rooms.is_empty() {
        let _ = settings.set(&AlertsByRoom::default());
    }
}

/// Whether `notice` may pop up. What is not one of the room's messages, such as a call, does
/// whatever the room's choice.
pub fn pops_up(settings: &SettingsService, notice: &NotificationVm) -> bool {
    !is_message(notice) || of(settings, &notice.room).pop_ups
}

/// Whether `notice` makes a sound.
pub fn sounds(settings: &SettingsService, notice: &NotificationVm) -> bool {
    match of(settings, &notice.room).sound {
        AlertSound::Mentions => notice.kind == NotificationKind::Mention,
        AlertSound::All => is_message(notice),
        AlertSound::Never => false,
    }
}

const fn is_message(notice: &NotificationVm) -> bool {
    matches!(
        notice.kind,
        NotificationKind::Mention | NotificationKind::Messages(_) | NotificationKind::Reaction
    )
}
