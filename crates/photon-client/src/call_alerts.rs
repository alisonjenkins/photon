//! Being told of a call: the notification a caller sends when they start one (MSC4075), and
//! the declines that answer it (MSC4310), from every joined room; and telling a room of a call
//! this account starts.
//!
//! [`CallAlerts`] starts before the first sync and hears each room, open or not. It passes on
//! only what is meant for this account and still in time: a notification that mentions someone
//! else, or comes from an ignored person or a muted room, stops here. One whose time ran out
//! before it came, as Photon was closed or offline, is passed on as a call of the past.
//!
//! In an encrypted room the notification can arrive a moment before the key that opens it,
//! since keys come over their own sync. A fresh event that cannot be read in a room with a
//! call going is tried again for a few seconds, from what the client already has.

use std::time::Duration;

use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use matrix_sdk::Room;
use matrix_sdk::event_handler::EventHandlerDropGuard;
use matrix_sdk::notification_settings::RoomNotificationMode;
use matrix_sdk::ruma::api::client::state::get_state_event_for_key;
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::events::AnySyncTimelineEvent;
use matrix_sdk::ruma::events::room::encrypted::OriginalSyncRoomEncryptedEvent;
use matrix_sdk::ruma::events::room::message::RoomMessageEventContent;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{EventId, MilliSecondsSinceUnixEpoch, RoomId, UserId};
use photon_matrixrtc::membership_send::{SENT_EVENT_TYPE, state_key};
use photon_platform::ui_wake;
use serde_json::{Value, json};

use crate::bots::bots_in;
use crate::rooms::{CallMember, call_member};
use crate::sticky_members;
use crate::{CallIntent, SignedIn};

/// The notification's type, as clients send it today and as the spec will name it.
const NOTIFICATION_TYPES: [&str; 2] = ["org.matrix.msc4075.rtc.notification", "m.rtc.notification"];
/// The decline's type, the one sent first.
const DECLINE_TYPES: [&str; 2] = ["org.matrix.msc4310.rtc.decline", "m.rtc.decline"];

/// A sender's clock further than this from the homeserver's is not used (MSC4075).
const MAX_CLOCK_OFFSET_MS: u64 = 20_000;
/// The longest a caller can ask to ring, whatever lifetime they send.
const MAX_LIFETIME_MS: u64 = 120_000;
/// The waits between tries to read an event whose key has not come.
const RETRY_READ_MS: [u64; 5] = [250, 500, 1_000, 2_000, 4_000];

/// Something about a call to tell the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallAlert {
    /// Someone started a call and wants this account told.
    Started(CallNotification),
    /// Someone rang while this device could not hear it, `sent_ms` after the Unix epoch.
    Past {
        call: CallNotification,
        sent_ms: u64,
    },
    /// `user_id`, who may be this account on another device, declined a notification.
    Declined {
        room_id: String,
        notification_id: String,
        user_id: String,
    },
}

/// A call someone started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallNotification {
    pub room_id: String,
    pub room_name: String,
    /// The notification's event id, which a decline answers.
    pub notification_id: String,
    pub caller: CallMember,
    /// The caller asks to ring, not only to notify.
    pub ring: bool,
    /// The chat is between two people.
    pub direct: bool,
    /// The caller asks for this account by name, not only for the whole room.
    pub by_name: bool,
    pub intent: CallIntent,
    /// How long from now the notification stands.
    pub rings_for: Duration,
}

impl CallNotification {
    /// Whether the call rings here, and is not only told of: one between two people does, and
    /// one that asks for this account by name.
    #[must_use]
    pub const fn rings(&self) -> bool {
        self.ring && (self.direct || self.by_name)
    }
}

/// The [`CallAlert`]s of one session. Drop it to stop listening.
pub struct CallAlerts {
    alerts: UnboundedReceiver<CallAlert>,
    _handler: EventHandlerDropGuard,
}

impl std::fmt::Debug for CallAlerts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CallAlerts").finish_non_exhaustive()
    }
}

impl CallAlerts {
    /// Listen to every room of `client`. Start it before the first sync.
    #[must_use]
    pub fn start(client: &matrix_sdk::Client) -> Self {
        let (sender, alerts) = unbounded();
        let handle = client.add_event_handler(move |raw: Raw<AnySyncTimelineEvent>, room: Room| {
            let sender = sender.clone();
            async move { heard(raw, room, sender).await }
        });
        Self {
            alerts,
            _handler: client.event_handler_drop_guard(handle),
        }
    }

    /// The next alert, or `None` when nothing is waiting. Never blocks.
    pub fn try_next(&mut self) -> Option<CallAlert> {
        self.alerts.try_recv().ok()
    }
}

/// What an event's type makes it to us.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Notification,
    Decline,
    /// Could be either, once it can be read.
    Encrypted,
}

fn kind_of(event_type: &str) -> Option<Kind> {
    if NOTIFICATION_TYPES.contains(&event_type) {
        Some(Kind::Notification)
    } else if DECLINE_TYPES.contains(&event_type) {
        Some(Kind::Decline)
    } else if event_type == "m.room.encrypted" {
        Some(Kind::Encrypted)
    } else {
        None
    }
}

fn kind_of_raw(raw: &Raw<AnySyncTimelineEvent>) -> Option<Kind> {
    kind_of(&raw.get_field::<String>("type").ok().flatten()?)
}

async fn heard(raw: Raw<AnySyncTimelineEvent>, room: Room, sender: UnboundedSender<CallAlert>) {
    match kind_of_raw(&raw) {
        None => {}
        Some(Kind::Encrypted) => {
            let call = room.has_active_room_call() || !sticky_members::people(&room).is_empty();
            if call && is_fresh(&raw) {
                // Not awaited: sync waits for its handlers.
                matrix_sdk::executor::spawn(read_later(raw, room, sender));
            }
        }
        Some(_) => pass_on(&raw, &room, &sender).await,
    }
}

/// Whether the event is recent enough to still ring for.
fn is_fresh(raw: &Raw<AnySyncTimelineEvent>) -> bool {
    raw.get_field::<u64>("origin_server_ts")
        .ok()
        .flatten()
        .is_some_and(|sent| now_ms().saturating_sub(sent) < MAX_LIFETIME_MS)
}

/// Try to read `raw` as its key arrives, and pass on what it was.
async fn read_later(
    raw: Raw<AnySyncTimelineEvent>,
    room: Room,
    sender: UnboundedSender<CallAlert>,
) {
    let encrypted: Raw<OriginalSyncRoomEncryptedEvent> = raw.cast_unchecked();
    for wait in RETRY_READ_MS {
        matrix_sdk::sleep::sleep(Duration::from_millis(wait)).await;
        if let Ok(event) = room.decrypt_event(&encrypted, None).await {
            // Most are messages, which `pass_on` leaves alone. Either way it is read now.
            pass_on(event.raw(), &room, &sender).await;
            return;
        }
    }
}

async fn pass_on(
    raw: &Raw<AnySyncTimelineEvent>,
    room: &Room,
    sender: &UnboundedSender<CallAlert>,
) {
    let Ok(event) = serde_json::from_str::<Value>(raw.json().get()) else {
        return;
    };
    let alert = match kind_of_raw(raw) {
        Some(Kind::Notification) => started(&event, room).await,
        Some(Kind::Decline) => declined(&event, room.room_id()),
        Some(Kind::Encrypted) | None => None,
    };
    if let Some(alert) = alert
        && sender.unbounded_send(alert).is_ok()
    {
        ui_wake::request();
    }
}

async fn started(event: &Value, room: &Room) -> Option<CallAlert> {
    let me = room.own_user_id();
    let read = Notified::read(event, me, now_ms())?;
    let past = read.rings_for.is_zero();
    if past && !read.ring {
        return None;
    }
    let caller = UserId::parse(&read.caller).ok()?;
    let room_id = room.room_id();
    if room.cached_user_defined_notification_mode() == Some(RoomNotificationMode::Mute) {
        tracing::info!(%room_id, "a call started in a muted room; not telling");
        return None;
    }
    if room.client().is_user_ignored(&caller).await {
        tracing::info!(%room_id, "an ignored person started a call; not telling");
        return None;
    }
    tracing::info!(%room_id, ring = read.ring, rings_for = ?read.rings_for, "a call started");
    let call = CallNotification {
        room_id: room_id.to_string(),
        room_name: room
            .cached_display_name()
            .map_or_else(|| room_id.to_string(), |name| name.to_string()),
        notification_id: read.id,
        caller: call_member(room, &caller).await,
        ring: read.ring,
        direct: is_direct(room).await,
        by_name: read.by_name,
        intent: read.intent,
        rings_for: read.rings_for,
    };
    Some(if past {
        CallAlert::Past {
            call,
            sent_ms: event.get("origin_server_ts")?.as_u64()?,
        }
    } else {
        CallAlert::Started(call)
    })
}

fn declined(event: &Value, room_id: &RoomId) -> Option<CallAlert> {
    Some(CallAlert::Declined {
        room_id: room_id.to_string(),
        notification_id: event
            .pointer("/content/m.relates_to/event_id")?
            .as_str()?
            .to_owned(),
        user_id: event.get("sender")?.as_str()?.to_owned(),
    })
}

/// A notification event, as far as the event alone tells.
#[derive(Debug, PartialEq, Eq)]
struct Notified {
    id: String,
    caller: String,
    ring: bool,
    by_name: bool,
    intent: CallIntent,
    rings_for: Duration,
}

impl Notified {
    /// Read `event` at `now` (Unix, in ms). `None` when it is `me` who called or it mentions
    /// others only. Nothing is left of `rings_for` once its time ran out.
    fn read(event: &Value, me: &UserId, now: u64) -> Option<Self> {
        let content = event.get("content")?;
        let caller = event.get("sender")?.as_str()?;
        if caller == me.as_str() || !mentions(content, me) {
            return None;
        }
        let sent = event.get("origin_server_ts")?.as_u64()?;
        // Their own clock, unless it is far off the homeserver's.
        let started = content
            .get("sender_ts")
            .and_then(Value::as_u64)
            .filter(|theirs| theirs.abs_diff(sent) <= MAX_CLOCK_OFFSET_MS)
            .unwrap_or(sent);
        let lifetime = content
            .get("lifetime")
            .and_then(Value::as_u64)?
            .min(MAX_LIFETIME_MS);
        let left = started
            .saturating_add(lifetime)
            .saturating_sub(now)
            .min(lifetime);
        Some(Self {
            id: event.get("event_id")?.as_str()?.to_owned(),
            caller: caller.to_owned(),
            ring: content.get("notification_type").and_then(Value::as_str) == Some("ring"),
            by_name: names(content, me),
            intent: match content.get("m.call.intent").and_then(Value::as_str) {
                Some("audio") => CallIntent::Audio,
                Some("video") => CallIntent::Video,
                _ => CallIntent::Unspecified,
            },
            rings_for: Duration::from_millis(left),
        })
    }
}

/// Whether `content` mentions `me`, by name or with the whole room.
fn mentions(content: &Value, me: &UserId) -> bool {
    content.pointer("/m.mentions/room").and_then(Value::as_bool) == Some(true)
        || names(content, me)
}

/// Whether `content` mentions `me` by name.
fn names(content: &Value, me: &UserId) -> bool {
    content
        .pointer("/m.mentions/user_ids")
        .and_then(Value::as_array)
        .is_some_and(|users| users.iter().any(|user| user.as_str() == Some(me.as_str())))
}

fn now_ms() -> u64 {
    MilliSecondsSinceUnixEpoch::now().get().into()
}

/// How long a call this account starts rings, and someone it rings into a call.
pub const RINGS_FOR: Duration = Duration::from_millis(LIFETIME_MS);
const LIFETIME_MS: u64 = 30_000;

/// Why the room was not told of a call.
#[derive(Debug, thiserror::Error)]
pub enum AnnounceCallError {
    #[error("{id} is not a Matrix id")]
    InvalidId { id: String },
    #[error("{room_id} is not a room this account knows")]
    UnknownRoom { room_id: String },
    #[error("the homeserver did not say which event is our call membership")]
    Membership(#[source] matrix_sdk::HttpError),
    #[error("our call membership came back with no event id")]
    MembershipWithoutId,
    #[error("the homeserver did not take the call notification")]
    Request(#[source] matrix_sdk::Error),
}

/// Tell `room_id` that this account started the call it is in: the other person's devices ring
/// in a chat between two, and in a larger room everyone is notified (MSC4075).
///
/// Send it once the call membership of this device is sent, which the notification refers to.
///
/// # Errors
/// [`AnnounceCallError`]: nobody was told. The call itself is not affected.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "call.announce", skip_all, fields(session_id = %signed_in.session_id, room_id))]
pub async fn announce_call(
    signed_in: &SignedIn,
    room_id: &str,
    intent: CallIntent,
) -> Result<(), AnnounceCallError> {
    let room = known_room(signed_in, room_id)?;
    let ring = is_direct(&room).await;
    notify(&room, None, ring, intent).await?;
    tracing::info!(ring, "told the room of the call");
    Ok(())
}

/// Ring `user_id`, and nobody else, into the call this device is in in `room_id`.
///
/// # Errors
/// [`AnnounceCallError`]: they were not rung. The call itself is not affected.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "call.ring_person", skip_all, fields(session_id = %signed_in.session_id, room_id))]
pub async fn ring_person(
    signed_in: &SignedIn,
    room_id: &str,
    user_id: &str,
    intent: CallIntent,
) -> Result<(), AnnounceCallError> {
    let user = UserId::parse(user_id).map_err(|_| AnnounceCallError::InvalidId {
        id: user_id.to_owned(),
    })?;
    let room = known_room(signed_in, room_id)?;
    notify(&room, Some(&user), true, intent).await?;
    tracing::info!("rang someone into the call");
    Ok(())
}

fn known_room(signed_in: &SignedIn, room_id: &str) -> Result<Room, AnnounceCallError> {
    let id = RoomId::parse(room_id).map_err(|_| AnnounceCallError::InvalidId {
        id: room_id.to_owned(),
    })?;
    signed_in
        .client
        .get_room(&id)
        .ok_or_else(|| AnnounceCallError::UnknownRoom {
            room_id: room_id.to_owned(),
        })
}

/// Send the call notification to `only`, or to the whole room.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn notify(
    room: &Room,
    only: Option<&UserId>,
    ring: bool,
    intent: CallIntent,
) -> Result<(), AnnounceCallError> {
    let membership = own_membership(room).await?;
    let mut content = notification(&membership, ring, intent, now_ms());
    if let (Some(user), Some(fields)) = (only, content.as_object_mut()) {
        fields.insert("m.mentions".to_owned(), json!({"user_ids": [user]}));
    }
    let [event_type, ..] = NOTIFICATION_TYPES;
    room.send_raw(event_type, content)
        .await
        .map_err(AnnounceCallError::Request)?;
    Ok(())
}

/// Tell `room_id`, where this account is in a call, `words` about it: a quiet message that
/// every client shows in the chat. Resolves once the homeserver took it.
///
/// # Errors
/// [`AnnounceCallError`]: the room was not told.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "call.tell", skip_all, fields(session_id = %signed_in.session_id, room_id))]
pub async fn tell_call(
    signed_in: &SignedIn,
    room_id: &str,
    words: &str,
) -> Result<(), AnnounceCallError> {
    let id = RoomId::parse(room_id).map_err(|_| AnnounceCallError::InvalidId {
        id: room_id.to_owned(),
    })?;
    let room = signed_in
        .client
        .get_room(&id)
        .ok_or_else(|| AnnounceCallError::UnknownRoom {
            room_id: room_id.to_owned(),
        })?;
    room.send(RoomMessageEventContent::notice_plain(words))
        .await
        .map_err(AnnounceCallError::Request)?;
    Ok(())
}

/// The event id of this device's call membership in `room`, as the homeserver has it now: sync
/// may not have brought it yet.
pub async fn own_membership(room: &Room) -> Result<String, AnnounceCallError> {
    let client = room.client();
    let device = client.device_id().map(ToString::to_string).unwrap_or_default();
    let mut request = get_state_event_for_key::v3::Request::new(
        room.room_id().to_owned(),
        StateEventType::from(SENT_EVENT_TYPE),
        state_key(room.own_user_id().as_str(), &device),
    );
    request.format = get_state_event_for_key::v3::StateEventFormat::Event;
    let answer = client
        .send(request)
        .await
        .map_err(AnnounceCallError::Membership)?;
    serde_json::from_str::<Value>(answer.event_or_content.get())
        .ok()
        .and_then(|event| Some(event.get("event_id")?.as_str()?.to_owned()))
        .ok_or(AnnounceCallError::MembershipWithoutId)
}

fn notification(membership: &str, ring: bool, intent: CallIntent, now: u64) -> Value {
    let mut content = json!({
        "sender_ts": now,
        "lifetime": LIFETIME_MS,
        "notification_type": if ring { "ring" } else { "notification" },
        "m.mentions": {"user_ids": [], "room": true},
        "m.relates_to": {"rel_type": "m.reference", "event_id": membership},
    });
    let intent = match intent {
        CallIntent::Audio => "audio",
        CallIntent::Video => "video",
        CallIntent::Unspecified => return content,
    };
    if let Some(fields) = content.as_object_mut() {
        fields.insert("m.call.intent".to_owned(), json!(intent));
    }
    content
}

/// Whether `room` is a chat between two people. The person called may not have it marked as
/// direct, so two people count too, whatever bots keep the room going.
async fn is_direct(room: &Room) -> bool {
    if room.direct_targets_length() > 0 || room.active_members_count() <= 2 {
        return true;
    }
    let bots = u64::try_from(bots_in(room).await.len()).unwrap_or(u64::MAX);
    room.active_members_count().saturating_sub(bots) <= 2
}

/// Why a call was not declined.
#[derive(Debug, thiserror::Error)]
pub enum DeclineCallError {
    #[error("{id} is not a Matrix id")]
    InvalidId { id: String },
    #[error("{room_id} is not a room this account knows")]
    UnknownRoom { room_id: String },
    #[error("the homeserver did not take the decline")]
    Request(#[source] matrix_sdk::Error),
}

/// Decline the call notification `notification_id` in `room_id`: the caller is told, and this
/// account's other devices stop ringing.
///
/// # Errors
/// [`DeclineCallError::InvalidId`] or [`DeclineCallError::UnknownRoom`] before anything is
/// sent; [`DeclineCallError::Request`] when the homeserver refuses or cannot be reached.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "call.decline", skip_all, fields(session_id = %signed_in.session_id, room_id))]
pub async fn decline_call(
    signed_in: &SignedIn,
    room_id: &str,
    notification_id: &str,
) -> Result<(), DeclineCallError> {
    let id = RoomId::parse(room_id).map_err(|_| DeclineCallError::InvalidId {
        id: room_id.to_owned(),
    })?;
    let event = EventId::parse(notification_id).map_err(|_| DeclineCallError::InvalidId {
        id: notification_id.to_owned(),
    })?;
    let room = signed_in
        .client
        .get_room(&id)
        .ok_or_else(|| DeclineCallError::UnknownRoom {
            room_id: room_id.to_owned(),
        })?;
    let [event_type, ..] = DECLINE_TYPES;
    room.send_raw(
        event_type,
        json!({"m.relates_to": {"rel_type": "m.reference", "event_id": event}}),
    )
    .await
    .map_err(DeclineCallError::Request)?;
    tracing::info!("call declined");
    Ok(())
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use matrix_sdk::ruma::user_id;

    use super::*;

    const SENT: u64 = 1_800_000_000_000;

    fn event() -> Value {
        json!({
            "type": "org.matrix.msc4075.rtc.notification",
            "event_id": "$ring",
            "sender": "@ana:example.org",
            "origin_server_ts": SENT,
            "content": {
                "sender_ts": SENT,
                "lifetime": 30_000,
                "notification_type": "ring",
                "m.call.intent": "audio",
                "m.mentions": {"user_ids": ["@me:example.org"]},
            },
        })
    }

    #[test]
    fn what_is_sent_reads_back_as_what_it_was() {
        let mut sent = event();
        sent["content"] = notification("$member", true, CallIntent::Video, SENT);
        assert_eq!(
            read_at(&sent, SENT),
            Some(Notified {
                id: "$ring".to_owned(),
                caller: "@ana:example.org".to_owned(),
                ring: true,
                by_name: false,
                intent: CallIntent::Video,
                rings_for: Duration::from_secs(30),
            })
        );
        sent["content"] = notification("$member", false, CallIntent::Unspecified, SENT);
        let quiet = read_at(&sent, SENT);
        assert_eq!(
            quiet.map(|read| (read.ring, read.intent)),
            Some((false, CallIntent::Unspecified))
        );
    }

    fn read_at(event: &Value, now: u64) -> Option<Notified> {
        Notified::read(event, user_id!("@me:example.org"), now)
    }

    #[test]
    fn a_ring_for_me_is_read_with_the_time_it_has_left() {
        assert_eq!(
            read_at(&event(), SENT + 10_000),
            Some(Notified {
                id: "$ring".to_owned(),
                caller: "@ana:example.org".to_owned(),
                ring: true,
                by_name: true,
                intent: CallIntent::Audio,
                rings_for: Duration::from_secs(20),
            })
        );
    }

    #[test]
    fn a_ring_whose_time_ran_out_has_nothing_left() {
        let left = |now| read_at(&event(), now).map(|read| read.rings_for);
        assert_eq!(left(SENT + 29_999), Some(Duration::from_millis(1)));
        assert_eq!(left(SENT + 30_000), Some(Duration::ZERO));
    }

    #[test]
    fn a_senders_clock_counts_only_near_the_homeservers() {
        let mut near = event();
        near["content"]["sender_ts"] = json!(SENT - 20_000);
        assert_eq!(
            read_at(&near, SENT).map(|read| read.rings_for),
            Some(Duration::from_secs(10))
        );
        let mut far = event();
        far["content"]["sender_ts"] = json!(SENT + 20_001);
        assert_eq!(
            read_at(&far, SENT).map(|read| read.rings_for),
            Some(Duration::from_secs(30))
        );
    }

    #[test]
    fn no_caller_can_ring_for_longer_than_two_minutes() {
        let mut long = event();
        long["content"]["lifetime"] = json!(u64::MAX);
        assert_eq!(
            read_at(&long, SENT).map(|read| read.rings_for),
            Some(Duration::from_mins(2))
        );
        // A slow clock here must not add to it either.
        assert_eq!(
            read_at(&event(), SENT - 60_000).map(|read| read.rings_for),
            Some(Duration::from_secs(30))
        );
    }

    #[test]
    fn my_own_call_and_one_for_others_are_not_for_me() {
        let mut mine = event();
        mine["sender"] = json!("@me:example.org");
        assert_eq!(read_at(&mine, SENT), None);
        let mut others = event();
        others["content"]["m.mentions"] = json!({"user_ids": ["@bo:example.org"], "room": false});
        assert_eq!(read_at(&others, SENT), None);
        let mut nobody = event();
        nobody["content"]
            .as_object_mut()
            .expect("an object")
            .remove("m.mentions");
        assert_eq!(read_at(&nobody, SENT), None);
    }

    #[test]
    fn a_call_for_the_whole_room_is_for_me() {
        let mut room = event();
        room["content"]["m.mentions"] = json!({"room": true});
        room["content"]["notification_type"] = json!("notification");
        room["content"]["m.call.intent"] = json!("video");
        let read = read_at(&room, SENT).expect("for me");
        assert!(!read.ring);
        assert_eq!(read.intent, CallIntent::Video);
    }
}
