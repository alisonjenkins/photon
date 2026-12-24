//! Raised hands and emoji in a call, in the events Element Call uses.
//!
//! - A raised hand is an `m.reaction` with the hand emoji on the sender's own call membership
//!   event; redacting it lowers the hand.
//! - An emoji is an `io.element.call.reaction` event that refers to that membership.
//!
//! Both count only on a membership of the sender's own, so nobody can raise another person's
//! hand. [`CallReactionWatch`] hears every room and passes on what is in a call; which call
//! this device is in is the caller's to know.
//!
//! In an encrypted room an emoji can arrive a moment before the key that opens it, as a call
//! notification can (see `call_alerts`), so a fresh event that cannot be read is tried again.

use std::time::Duration;

use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use futures_util::StreamExt as _;
use matrix_sdk::Room;
use matrix_sdk::event_handler::EventHandlerDropGuard;
use matrix_sdk::room::{IncludeRelations, RelationsOptions};
use matrix_sdk::ruma::events::relation::RelationType;
use matrix_sdk::ruma::events::room::encrypted::OriginalSyncRoomEncryptedEvent;
use matrix_sdk::ruma::events::{AnySyncTimelineEvent, TimelineEventType};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{EventId, MilliSecondsSinceUnixEpoch, OwnedRoomId, RoomId, uint};
use photon_matrixrtc::membership::MEMBERSHIP_EVENT_TYPES;
use photon_platform::ui_wake;
use serde_json::{Value, json};
use unicode_segmentation::UnicodeSegmentation as _;

use crate::SignedIn;
use crate::call_alerts::{AnnounceCallError, own_membership};
use crate::call_members::{CallMemberReadError, room_memberships};

/// The type of an emoji sent in a call.
const EMOJI_TYPE: &str = "io.element.call.reaction";
const REACTION_TYPE: &str = "m.reaction";
const REDACTION_TYPE: &str = "m.room.redaction";
/// The hand Element Call reacts with.
const HAND: &str = "\u{1f590}\u{fe0f}";
/// Drawn like an emoji or not, it is the same hand.
const VARIATION: char = '\u{fe0f}';

/// An emoji older than this is history from before a gap in the connection, not news.
const FRESH_MS: u64 = 60_000;
/// The longest emoji there is, in bytes, with room to spare: one with more marks piled on is
/// not an emoji.
const EMOJI_BYTES: usize = 64;
/// How many memberships [`raised_hands`] asks the homeserver about. Each is one request, and one
/// person can have many memberships.
const MAX_LOOKUPS: usize = 256;
/// How many of those requests run at once.
const LOOKUPS_AT_ONCE: usize = 8;
/// The waits between tries to read an emoji whose key has not come.
const RETRY_READ_MS: [u64; 4] = [250, 500, 1_000, 2_000];

/// A hand that is up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RaisedHand {
    /// The reaction's event id. Redacting it lowers the hand.
    pub event_id: String,
    pub user_id: String,
    /// The call membership the hand was raised on; the hand is down once that is gone.
    pub membership: String,
    /// When it was raised, by the homeserver's clock (Unix, in ms).
    pub raised_ms: u64,
}

/// Something that happened to the hands and emoji of a room's call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallReaction {
    Hand { room_id: String, hand: RaisedHand },
    /// `event_id` was redacted; it may have been a hand.
    Redacted { room_id: String, event_id: String },
    Emoji {
        room_id: String,
        user_id: String,
        emoji: String,
    },
    /// The event ids of the call memberships in the room now.
    Memberships {
        room_id: String,
        memberships: Vec<String>,
    },
}

impl CallReaction {
    #[must_use]
    pub fn room_id(&self) -> &str {
        match self {
            Self::Hand { room_id, .. }
            | Self::Redacted { room_id, .. }
            | Self::Emoji { room_id, .. }
            | Self::Memberships { room_id, .. } => room_id,
        }
    }
}

/// The [`CallReaction`]s of one session. Drop it to stop listening.
pub struct CallReactionWatch {
    reactions: UnboundedReceiver<CallReaction>,
    _handler: EventHandlerDropGuard,
}

impl std::fmt::Debug for CallReactionWatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CallReactionWatch").finish_non_exhaustive()
    }
}

impl CallReactionWatch {
    /// Listen to every room of `client`. Start it before the first sync.
    #[must_use]
    pub fn start(client: &matrix_sdk::Client) -> Self {
        let (sender, reactions) = unbounded();
        let handle = client.add_event_handler(move |raw: Raw<AnySyncTimelineEvent>, room: Room| {
            let sender = sender.clone();
            async move { heard(raw, room, sender).await }
        });
        Self {
            reactions,
            _handler: client.event_handler_drop_guard(handle),
        }
    }

    /// The next one, or `None` when nothing is waiting. Never blocks.
    pub fn try_next(&mut self) -> Option<CallReaction> {
        self.reactions.try_recv().ok()
    }
}

/// What an event's type makes it to us.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Hand,
    Emoji,
    Redaction,
    Membership,
    /// Could be an emoji, once it can be read.
    Encrypted,
}

fn kind_of(raw: &Raw<AnySyncTimelineEvent>) -> Option<Kind> {
    let event_type = raw.get_field::<String>("type").ok().flatten()?;
    match event_type.as_str() {
        REACTION_TYPE => Some(Kind::Hand),
        EMOJI_TYPE => Some(Kind::Emoji),
        REDACTION_TYPE => Some(Kind::Redaction),
        "m.room.encrypted" => Some(Kind::Encrypted),
        other => MEMBERSHIP_EVENT_TYPES
            .contains(&other)
            .then_some(Kind::Membership),
    }
}

async fn heard(raw: Raw<AnySyncTimelineEvent>, room: Room, sender: UnboundedSender<CallReaction>) {
    match kind_of(&raw) {
        None => {}
        Some(Kind::Encrypted) => {
            if in_call(&room) && is_fresh(&raw) {
                // Not awaited: sync waits for its handlers.
                matrix_sdk::executor::spawn(read_later(raw, room, sender));
            }
        }
        Some(kind) => pass_on(kind, &raw, &room, &sender).await,
    }
}

/// Whether this account is in `room`'s call, on any device.
fn in_call(room: &Room) -> bool {
    room.active_room_call_participants()
        .iter()
        .any(|user| user == room.own_user_id())
}

fn is_fresh(raw: &Raw<AnySyncTimelineEvent>) -> bool {
    raw.get_field::<u64>("origin_server_ts")
        .ok()
        .flatten()
        .is_some_and(|sent| now_ms().saturating_sub(sent) < FRESH_MS)
}

fn now_ms() -> u64 {
    MilliSecondsSinceUnixEpoch::now().get().into()
}

/// Try to read `raw` as its key arrives, and pass on what it was.
async fn read_later(
    raw: Raw<AnySyncTimelineEvent>,
    room: Room,
    sender: UnboundedSender<CallReaction>,
) {
    let encrypted: Raw<OriginalSyncRoomEncryptedEvent> = raw.cast_unchecked();
    for wait in RETRY_READ_MS {
        matrix_sdk::sleep::sleep(Duration::from_millis(wait)).await;
        if let Ok(event) = room.decrypt_event(&encrypted, None).await {
            if kind_of(event.raw()) == Some(Kind::Emoji) {
                pass_on(Kind::Emoji, event.raw(), &room, &sender).await;
            }
            return;
        }
    }
}

async fn pass_on(
    kind: Kind,
    raw: &Raw<AnySyncTimelineEvent>,
    room: &Room,
    sender: &UnboundedSender<CallReaction>,
) {
    let Ok(event) = serde_json::from_str::<Value>(raw.json().get()) else {
        return;
    };
    let Some(reaction) = reaction_of(kind, raw, &event, room).await else {
        return;
    };
    // The watch was dropped; its handler goes with it.
    if sender.unbounded_send(reaction).is_ok() {
        ui_wake::request();
    }
}

async fn reaction_of(
    kind: Kind,
    raw: &Raw<AnySyncTimelineEvent>,
    event: &Value,
    room: &Room,
) -> Option<CallReaction> {
    let room_id = room.room_id().to_string();
    match kind {
        Kind::Hand => {
            let hand = hand_of(event)?;
            owns(room, &hand.membership, &hand.user_id)
                .await
                .then_some(CallReaction::Hand { room_id, hand })
        }
        Kind::Emoji => {
            let (user_id, membership) = (text(event, "/sender")?, target(event)?);
            let emoji = first_emoji(&text(event, "/content/emoji")?)?;
            (is_fresh(raw) && owns(room, &membership, &user_id).await).then_some(
                CallReaction::Emoji {
                    room_id,
                    user_id,
                    emoji,
                },
            )
        }
        Kind::Redaction => Some(CallReaction::Redacted {
            room_id,
            // Newer room versions keep it in the content.
            event_id: text(event, "/redacts").or_else(|| text(event, "/content/redacts"))?,
        }),
        Kind::Membership => Some(CallReaction::Memberships {
            room_id,
            memberships: memberships(room)
                .await
                .ok()?
                .into_iter()
                .map(|(event_id, _)| event_id)
                .collect(),
        }),
        Kind::Encrypted => None,
    }
}

fn text(event: &Value, at: &str) -> Option<String> {
    Some(event.pointer(at)?.as_str()?.to_owned())
}

/// The event that `event` refers to.
fn target(event: &Value) -> Option<String> {
    text(event, "/content/m.relates_to/event_id")
}

/// The hand `event` raises, if that is what it is. A redacted one no longer names a key.
fn hand_of(event: &Value) -> Option<RaisedHand> {
    let key = text(event, "/content/m.relates_to/key")?;
    if key.trim_end_matches(VARIATION) != HAND.trim_end_matches(VARIATION) {
        return None;
    }
    Some(RaisedHand {
        event_id: text(event, "/event_id")?,
        user_id: text(event, "/sender")?,
        membership: target(event)?,
        raised_ms: event.get("origin_server_ts")?.as_u64()?,
    })
}

/// The first emoji of `sent`, as whoever sent more meant one.
fn first_emoji(sent: &str) -> Option<String> {
    let first = sent.graphemes(true).next()?.trim();
    (!first.is_empty() && first.len() <= EMOJI_BYTES).then(|| first.to_owned())
}

/// The call memberships in `room` that stand now: each one's event id and who sent it.
async fn memberships(room: &Room) -> Result<Vec<(String, String)>, CallMemberReadError> {
    let events = room_memberships(room).await?;
    Ok(events
        .iter()
        // Leaving a call empties its membership.
        .filter(|event| {
            event
                .get("content")
                .and_then(Value::as_object)
                .is_some_and(|content| !content.is_empty())
        })
        .filter_map(|event| Some((text(event, "/event_id")?, text(event, "/sender")?)))
        .collect())
}

/// Whether `membership` is a call membership `user` has in `room` now.
async fn owns(room: &Room, membership: &str, user: &str) -> bool {
    memberships(room).await.is_ok_and(|all| {
        all.iter()
            .any(|(event_id, sender)| event_id == membership && sender == user)
    })
}

/// Why a hand or an emoji was not sent, or the hands that are up not found.
#[derive(Debug, thiserror::Error)]
pub enum CallReactionError {
    #[error("{id} is not a Matrix id")]
    InvalidId { id: String },
    #[error("{room_id} is not a room this account knows")]
    UnknownRoom { room_id: String },
    #[error("our call membership was not found")]
    Membership(#[source] AnnounceCallError),
    #[error("the memberships of the call could not be read")]
    Members(#[source] CallMemberReadError),
    #[error("the homeserver did not take the reaction")]
    Request(#[source] matrix_sdk::Error),
    #[error("the homeserver did not take the hand back")]
    Redact(#[source] matrix_sdk::HttpError),
}

fn room_of(signed_in: &SignedIn, room_id: &str) -> Result<Room, CallReactionError> {
    let id: OwnedRoomId = RoomId::parse(room_id).map_err(|_| CallReactionError::InvalidId {
        id: room_id.to_owned(),
    })?;
    signed_in
        .client
        .get_room(&id)
        .ok_or_else(|| CallReactionError::UnknownRoom {
            room_id: room_id.to_owned(),
        })
}

/// The hands that are up in the call of `room_id`, asked of the homeserver: those raised before
/// this device joined came with no sync it can count on having heard.
///
/// # Errors
/// [`CallReactionError`]: the room is not known, or its memberships cannot be read. A
/// membership the homeserver does not answer for counts as a hand that is down.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "call.hands", skip_all, fields(session_id = %signed_in.session_id, room_id))]
pub async fn raised_hands(
    signed_in: &SignedIn,
    room_id: &str,
) -> Result<Vec<RaisedHand>, CallReactionError> {
    let room = room_of(signed_in, room_id)?;
    let members = memberships(&room).await.map_err(CallReactionError::Members)?;
    let asked = members.into_iter().take(MAX_LOOKUPS).map(|(membership, user)| {
        let room = room.clone();
        async move { hand_on(&room, &membership, &user).await }
    });
    let found = futures_util::stream::iter(asked)
        .buffered(LOOKUPS_AT_ONCE)
        .collect::<Vec<_>>();
    Ok(found.await.into_iter().flatten().collect())
}

/// The hand `user` has up on their `membership`, if any.
async fn hand_on(room: &Room, membership: &str, user: &str) -> Option<RaisedHand> {
    let event = EventId::parse(membership).ok()?;
    let options = RelationsOptions {
        limit: Some(uint!(50)),
        include_relations: IncludeRelations::RelationsOfTypeAndEventType(
            RelationType::Annotation,
            TimelineEventType::Reaction,
        ),
        ..RelationsOptions::default()
    };
    match room.relations(event, options).await {
        Ok(related) => related
            .chunk
            .iter()
            .filter_map(|event| serde_json::from_str::<Value>(event.raw().json().get()).ok())
            .filter_map(|event| hand_of(&event))
            .find(|hand| hand.user_id == user && hand.membership == membership),
        Err(error) => {
            tracing::debug!(%error, "could not ask whether a hand is up");
            None
        }
    }
}

/// Raise this account's hand in the call of `room_id`, which this device is in.
///
/// # Errors
/// [`CallReactionError`]: the hand is not up.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "call.raise_hand", skip_all, fields(session_id = %signed_in.session_id, room_id))]
pub async fn raise_hand(
    signed_in: &SignedIn,
    room_id: &str,
) -> Result<RaisedHand, CallReactionError> {
    let room = room_of(signed_in, room_id)?;
    let membership = own_membership(&room)
        .await
        .map_err(CallReactionError::Membership)?;
    let sent = room
        .send_raw(
            REACTION_TYPE,
            json!({"m.relates_to": {
                "rel_type": "m.annotation",
                "event_id": membership,
                "key": HAND,
            }}),
        )
        .await
        .map_err(CallReactionError::Request)?;
    Ok(RaisedHand {
        event_id: sent.response.event_id.to_string(),
        user_id: room.own_user_id().to_string(),
        membership,
        raised_ms: now_ms(),
    })
}

/// Lower the hand that `hand`, its event id, raised in `room_id`.
///
/// # Errors
/// [`CallReactionError`]: the hand is still up.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "call.lower_hand", skip_all, fields(session_id = %signed_in.session_id, room_id))]
pub async fn lower_hand(
    signed_in: &SignedIn,
    room_id: &str,
    hand: &str,
) -> Result<(), CallReactionError> {
    let room = room_of(signed_in, room_id)?;
    let event = EventId::parse(hand).map_err(|_| CallReactionError::InvalidId {
        id: hand.to_owned(),
    })?;
    room.redact(&event, None, None)
        .await
        .map_err(CallReactionError::Redact)?;
    Ok(())
}

/// Send `emoji`, which Element Call knows as `name`, to the call of `room_id`, which this device
/// is in.
///
/// # Errors
/// [`CallReactionError`]: nobody saw it.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "call.react", skip_all, fields(session_id = %signed_in.session_id, room_id))]
pub async fn react_in_call(
    signed_in: &SignedIn,
    room_id: &str,
    emoji: &str,
    name: &str,
) -> Result<(), CallReactionError> {
    let room = room_of(signed_in, room_id)?;
    let membership = own_membership(&room)
        .await
        .map_err(CallReactionError::Membership)?;
    room.send_raw(
        EMOJI_TYPE,
        json!({
            "m.relates_to": {"rel_type": "m.reference", "event_id": membership},
            "emoji": emoji,
            "name": name,
        }),
    )
    .await
    .map_err(CallReactionError::Request)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reaction(key: &str) -> Value {
        json!({
            "type": "m.reaction",
            "event_id": "$hand",
            "sender": "@ana:example.org",
            "origin_server_ts": 5,
            "content": {"m.relates_to": {
                "rel_type": "m.annotation", "event_id": "$member", "key": key,
            }},
        })
    }

    #[test]
    fn a_hand_counts_with_or_without_its_variation_mark_and_nothing_else_does() {
        for key in [HAND, "\u{1f590}"] {
            let hand = hand_of(&reaction(key)).map(|hand| (hand.event_id, hand.raised_ms));
            assert_eq!(hand, Some(("$hand".to_owned(), 5)), "{key:?}");
        }
        assert_eq!(hand_of(&reaction("\u{1f44d}")), None);
        let redacted = json!({"event_id": "$hand", "sender": "@ana:example.org", "content": {}});
        assert_eq!(hand_of(&redacted), None);
    }

    #[test]
    fn only_the_first_emoji_counts_and_a_pile_of_marks_is_none() {
        let first = |sent: &str| first_emoji(sent);
        assert_eq!(first("\u{1f44d}\u{1f389}").as_deref(), Some("\u{1f44d}"));
        let dizzy = "\u{1f635}\u{200d}\u{1f4ab}";
        assert_eq!(first(dizzy).as_deref(), Some(dizzy));
        assert_eq!(first(""), None);
        assert_eq!(first("  "), None);
        assert_eq!(first(&format!("a{}", "\u{301}".repeat(500))), None);
    }
}
