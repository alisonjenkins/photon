//! What a room is: its name, topic, picture, encryption and size, and the wait for a change.

use std::pin::pin;

use futures_util::StreamExt as _;
use futures_util::future::{Either, select};
use matrix_sdk::notification_settings::NotificationSettings;
use matrix_sdk::ruma::RoomId;
use matrix_sdk::ruma::events::room::member::SyncRoomMemberEvent;
use matrix_sdk::{EncryptionState, Room};
use photon_api::keeping::Keeping;
use photon_api::room_access::RoomAccess;
use photon_api::room_notify::RoomNotify;

use crate::bots::people_and_bots;
use crate::edit_room::edit_powers;
use crate::keeping::keeping;
use crate::join_requests::{JoinRequest, join_requests};
use crate::room_access::{let_in, room_access};
use crate::room_notify::room_notify;
use crate::room_rules::{RoomLevels, room_levels};
use crate::{Media, RoomEditPowers, RoomKind, RoomSummary, SignedIn};

/// What a room's panel shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomDetails {
    pub name: String,
    pub topic: Option<String>,
    /// The room's picture; in a direct chat without one, the other person's.
    pub avatar: Option<Media>,
    /// `None` when the homeserver has not said.
    pub encrypted: Option<bool>,
    /// Who may join and read.
    pub access: RoomAccess,
    /// The rooms, spaces as a rule, whose members may join.
    pub let_in: Vec<String>,
    /// The power level each action needs.
    pub levels: RoomLevels,
    /// How many people have joined.
    pub people: u64,
    /// How many bots that keep the room going have joined; `people` leaves them out.
    pub bots: u64,
    pub direct: bool,
    /// What the account may change.
    pub may: RoomEditPowers,
    /// The account may invite people.
    pub may_invite: bool,
    /// The people who ask to join, for an account that can answer them.
    pub requests: Vec<JoinRequest>,
    /// The account may refuse them.
    pub may_refuse: bool,
    /// Which messages notify.
    pub notify: RoomNotify,
}

/// Why a room's details were not read.
#[derive(Debug, thiserror::Error)]
pub enum RoomDetailsError {
    #[error("{room_id} is not a room this account knows")]
    UnknownRoom { room_id: String },
    #[error("{room_id} is no longer kept up to date")]
    Closed { room_id: String },
}

/// The details of `room_id`. With `known`, wait until they are no longer that.
///
/// # Errors
/// [`RoomDetailsError::UnknownRoom`] for a room this account does not know;
/// [`RoomDetailsError::Closed`] when the client stops while this waits.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.details", skip_all, fields(session_id = %signed_in.session_id, room_id, waits = known.is_some()))]
pub async fn room_details(
    signed_in: &SignedIn,
    room_id: &str,
    known: Option<RoomDetails>,
) -> Result<RoomDetails, RoomDetailsError> {
    let unknown = || RoomDetailsError::UnknownRoom {
        room_id: room_id.to_owned(),
    };
    let id = RoomId::parse(room_id).map_err(|_| unknown())?;
    let room = signed_in.client.get_room(&id).ok_or_else(unknown)?;
    if known.is_none()
        && room.encryption_state() == EncryptionState::Unknown
        && let Err(error) = room.request_encryption_state().await
    {
        tracing::debug!(%error, "encryption state not read; shown as not known");
    }
    // Subscribed before the read, so a change between the two is not missed.
    let mut changes = room.subscribe_info();
    // Someone asking to join changes nothing about the room itself.
    let member_events = room
        .client()
        .observe_room_events::<SyncRoomMemberEvent, Room>(&id);
    let mut people = member_events.subscribe();
    let settings = room.client().notification_settings().await;
    let mut push_rules = settings.subscribe_to_changes();
    // Asked for only while waiting, so a slow answer does not hold back the rest.
    let mut keeps = known.as_ref().and_then(|known| known.access.keeps);
    let mut ask = known.is_some();
    let told = || room.retention().and_then(|rule| rule.max_lifetime());
    let mut rule = told();
    loop {
        let details = read(&room, &settings, keeps).await;
        if known.as_ref() != Some(&details) {
            return Ok(details);
        }
        let rules_changed = pin!(push_rules.recv());
        let someone_moved = pin!(people.next());
        let (asking, last) = (ask, keeps);
        let asked = pin!(async {
            if asking {
                keeping(&room, last).await
            } else {
                std::future::pending().await
            }
        });
        let other_changes = select(select(rules_changed, someone_moved), asked);
        let goes_on = match select(pin!(changes.next()), other_changes).await {
            Either::Left((info, _)) => info.is_some(),
            Either::Right((Either::Right((answer, _)), _)) => {
                keeps = answer;
                ask = false;
                true
            }
            // Missed changes are changes too; the read above sees them all. The rules cannot
            // close while `settings` is held, nor the members' events while `member_events` is.
            Either::Right(_) => true,
        };
        // Sync tells of a new rule, but not of one from before this account's last start.
        let now = told();
        ask |= now != rule;
        rule = now;
        if !goes_on {
            return Err(RoomDetailsError::Closed {
                room_id: room_id.to_owned(),
            });
        }
    }
}

async fn read(
    room: &Room,
    settings: &NotificationSettings,
    keeps: Option<Keeping>,
) -> RoomDetails {
    let summary = RoomSummary::from_room(room).await;
    let levels = room.power_levels_or_default().await;
    let me = room.own_user_id();
    let (people, bots) = people_and_bots(room).await;
    RoomDetails {
        name: summary.display_name,
        topic: room.topic().filter(|topic| !topic.trim().is_empty()),
        avatar: summary.avatar,
        encrypted: match room.encryption_state() {
            EncryptionState::Unknown => None,
            state => Some(state.is_encrypted()),
        },
        access: room_access(room, keeps),
        let_in: let_in(room),
        levels: room_levels(&levels, me),
        people,
        bots,
        direct: summary.kind == RoomKind::Direct,
        may: edit_powers(&levels, me),
        may_invite: levels.user_can_invite(me),
        requests: join_requests(room, &levels).await,
        may_refuse: levels.user_can_kick(me),
        notify: room_notify(room, settings).await,
    }
}
