//! Reactions to someone's messages, newest first.
//!
//! The index holds only what was said, so these come from the events this device keeps. A
//! reaction is never encrypted, so its emoji is known even while the message is not.

use futures_util::future::join_all;
use matrix_sdk::deserialized_responses::TimelineEvent;
use matrix_sdk::ruma::events::reaction::SyncReactionEvent;
use matrix_sdk::ruma::events::relation::RelationType;
use matrix_sdk::ruma::events::room::message::{
    OriginalSyncRoomMessageEvent, Relation, RoomMessageEventContentWithoutRelation,
};
use matrix_sdk::ruma::{OwnedEventId, OwnedUserId, RoomId};
use matrix_sdk::{Client, Room};
use matrix_sdk_base::event_cache::store::{EventCacheStoreLockGuard, EventCacheStoreLockState};

use super::check::{
    BATCH, PAGE_HITS, PAGE_READS, SearchMessagesError, matches, message_of, name_in, thread_root,
};
use super::replies::answers;
use super::{SearchHit, SearchPage, SearchQuery, SearchScope};
use crate::origin::is_encrypted;
use crate::origin::sent_as;
use crate::valid_edit::is_valid_edit;

/// One reaction, and what it is to.
struct Given {
    room: Room,
    by: OwnedUserId,
    key: String,
    to: OwnedEventId,
    sent_ms: u64,
}

/// The reactions `query` asks for, newest first, leaving out the first `skip`. Its senders are
/// those who reacted and its times when they did; the rest is about the message.
pub async fn search(
    client: &Client,
    query: &SearchQuery,
    skip: usize,
) -> Result<SearchPage, SearchMessagesError> {
    let mut given = Vec::new();
    for room in rooms(client, &query.scope).await? {
        given.extend(given_in(client, &room, query).await?);
    }
    given.sort_by_key(|given| std::cmp::Reverse(given.sent_ms));
    let mut rest = given.get(skip..).unwrap_or_default();
    let mut hits = Vec::new();
    let mut read = 0_usize;
    while hits.len() < PAGE_HITS && read < PAGE_READS && !rest.is_empty() {
        let (batch, after) = rest.split_at(rest.len().min(BATCH));
        rest = after;
        read = read.saturating_add(batch.len());
        let checked = batch.iter().map(|given| hit(client, query, given));
        for found in join_all(checked).await {
            hits.extend(found?);
        }
    }
    tracing::debug!(
        hits = hits.len(),
        read,
        more = !rest.is_empty(),
        "reactions searched"
    );
    Ok(SearchPage {
        hits,
        next: (!rest.is_empty()).then(|| skip.saturating_add(read)),
    })
}

/// The joined rooms of `scope`.
pub(super) async fn rooms(client: &Client, scope: &SearchScope) -> Result<Vec<Room>, SearchMessagesError> {
    let mut rooms = client.joined_rooms();
    match scope {
        SearchScope::Everywhere => {}
        SearchScope::Rooms(asked) => {
            rooms.retain(|room| asked.iter().any(|id| id == room.room_id().as_str()));
        }
        SearchScope::DirectMessages => {
            let mut direct = Vec::new();
            for room in rooms {
                let is_dm = room.compute_is_dm().await;
                if is_dm.map_err(SearchMessagesError::DirectMessages)? {
                    direct.push(room);
                }
            }
            rooms = direct;
        }
    }
    Ok(rooms)
}

/// The kept events. The store is held only for one read at a time, as sync writes to it.
pub(super) async fn events(client: &Client) -> Result<EventCacheStoreLockGuard, SearchMessagesError> {
    let store = client.event_cache_store().lock().await;
    match store.map_err(|error| SearchMessagesError::Events(Box::new(error)))? {
        EventCacheStoreLockState::Clean(store) | EventCacheStoreLockState::Dirty(store) => {
            Ok(store)
        }
    }
}

pub(super) fn unread(error: impl std::error::Error + Send + Sync + 'static) -> SearchMessagesError {
    SearchMessagesError::Events(Box::new(error))
}

/// The reactions kept of `room` by whom and when `query` says. One taken back is not among
/// them.
async fn given_in(
    client: &Client,
    room: &Room,
    query: &SearchQuery,
) -> Result<Vec<Given>, SearchMessagesError> {
    let kept = events(client)
        .await?
        .get_room_events(room.room_id(), Some("m.reaction"), None)
        .await
        .map_err(unread)?;
    let given = kept.iter().filter_map(|event| {
        let reaction = event
            .raw()
            .deserialize_as_unchecked::<SyncReactionEvent>()
            .ok()?;
        let reaction = reaction.as_original()?;
        let sent_ms = reaction.origin_server_ts.get().into();
        let asked = query.from_ms.is_none_or(|from| sent_ms >= from)
            && query.until_ms.is_none_or(|until| sent_ms < until)
            && (query.senders.is_empty()
                || query
                    .senders
                    .iter()
                    .any(|id| id == reaction.sender.as_str()));
        asked.then(|| Given {
            room: room.clone(),
            by: reaction.sender.clone(),
            key: reaction.content.relates_to.key.clone(),
            to: reaction.content.relates_to.event_id.clone(),
            sent_ms,
        })
    });
    Ok(given.collect())
}

/// `given` as a result, when it is to a message `query` asks for. One to a message that is not
/// kept here is left out: whose it is cannot be told without asking the server for each.
async fn hit(
    client: &Client,
    query: &SearchQuery,
    given: &Given,
) -> Result<Option<SearchHit>, SearchMessagesError> {
    let room = given.room.room_id();
    let Some(event) = events(client)
        .await?
        .find_event(room, &given.to)
        .await
        .map_err(unread)?
    else {
        return Ok(None);
    };
    let Some(message) = message_of(&event) else {
        return Ok(None);
    };
    let author = message.sender.as_str();
    if !query.reacted_to.iter().any(|id| id == author)
        || message.sender == given.by
        || client.is_user_ignored(&given.by).await
    {
        return Ok(None);
    }
    if !answers(client, query, room, &message).await {
        return Ok(None);
    }
    let (said, says) = newest(client, room, event, &message).await?;
    let text = says.msgtype.body();
    if !matches(query, &message, &says) || !query.words.iter().all(|words| words.are_in(text)) {
        return Ok(None);
    }
    Ok(Some(SearchHit {
        room_id: room.to_string(),
        event_id: message.event_id.to_string(),
        thread_root: thread_root(&message).map(ToString::to_string),
        sender: name_in(&given.room, &given.by).await,
        sent_ms: given.sent_ms,
        text: text.to_owned(),
        decryption: sent_as(&said, is_encrypted(&given.room).await),
        reaction: Some(given.key.clone()),
    }))
}

/// What `message`, read from `event`, says now, with its author's newest edit, and the event that
/// says it.
async fn newest(
    client: &Client,
    room: &RoomId,
    event: TimelineEvent,
    message: &OriginalSyncRoomMessageEvent,
) -> Result<(TimelineEvent, RoomMessageEventContentWithoutRelation), SearchMessagesError> {
    let edits = events(client)
        .await?
        .find_event_relations(room, &message.event_id, Some(&[RelationType::Replacement]))
        .await
        .map_err(unread)?;
    let newest = edits
        .into_iter()
        .map(|(edit, _)| edit)
        .filter(|edit| is_valid_edit(&event, edit))
        .filter_map(|edit| Some((message_of(&edit)?, edit)))
        .max_by_key(|(edit, _)| edit.origin_server_ts);
    Ok(match newest.map(|(edit, event)| (event, edit.content.relates_to)) {
        Some((edited, Some(Relation::Replacement(edit)))) => (edited, edit.new_content),
        _ => (event, message.content.clone().into()),
    })
}
