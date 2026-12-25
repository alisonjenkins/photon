//! The index on this device: searching it, filling it and deleting it.

use std::path::Path;
use std::path::PathBuf;
use std::pin::Pin;
use std::time::Duration;

use futures_util::future::join_all;
use futures_util::stream::Peekable;
use futures_util::{Stream, StreamExt as _};
use matrix_sdk::deserialized_responses::TimelineEvent;
use matrix_sdk::event_cache::SearchBackfillStrategy;
use matrix_sdk::message_search::SearchError;
use matrix_sdk::ruma::events::room::message::{
    MessageType, OriginalSyncRoomMessageEvent, Relation, RoomMessageEventContentWithoutRelation,
    SyncRoomMessageEvent,
};
use matrix_sdk::ruma::events::{AnySyncMessageLikeEvent, AnySyncTimelineEvent, Mentions};
use matrix_sdk::ruma::{
    EventId, MilliSecondsSinceUnixEpoch, OwnedEventId, OwnedRoomId, RoomId, UserId,
};
use matrix_sdk::search_index::SearchIndexStoreKind;
use matrix_sdk::{Client, Room};

use super::replies::answers;
use super::words;
use super::{Holds, SearchHit, SearchPage, SearchQuery, SearchScope};
use crate::origin::is_encrypted;
use crate::origin::sent_as;
use crate::valid_edit::is_valid_edit;
use crate::{Sender, SignedIn};

/// The hits one page aims for. A page holds a few more when its last batch has several.
pub(super) const PAGE_HITS: usize = 20;

/// How many messages are read at once to check them.
pub(super) const BATCH: usize = 10;

/// The most messages read for one page. A rare filter over a long history gives a page with
/// few hits, and the rest on request, instead of a search without an end.
pub(super) const PAGE_READS: usize = 400;

/// Why a search gave nothing.
#[derive(Debug, thiserror::Error)]
pub enum SearchMessagesError {
    #[error("the message index could not be read")]
    Index(#[source] SearchError),
    #[error("the direct messages could not be told from the other rooms")]
    DirectMessages(#[source] matrix_sdk::Error),
    #[error("the messages kept on this device could not be read")]
    Events(#[source] Box<dyn std::error::Error + Send + Sync>),
}

/// Why the index was not deleted.
#[derive(Debug, thiserror::Error)]
#[error("the message index could not be deleted")]
pub struct ClearIndexError(#[source] std::io::Error);

type Found = (OwnedRoomId, MilliSecondsSinceUnixEpoch, OwnedEventId);
type FoundStream = Pin<Box<dyn Stream<Item = Result<Found, SearchError>> + Send>>;

/// The messages matching `query`, or the reactions when it asks for those, newest first, leaving out the first `skip` the index gives.
/// The next page's `skip` is [`SearchPage::next`].
///
/// # Errors
/// [`SearchMessagesError`]. A message that is found but cannot be read is left out instead.
#[tracing::instrument(name = "search.messages", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn search_messages(
    signed_in: &SignedIn,
    query: &SearchQuery,
    skip: usize,
) -> Result<SearchPage, SearchMessagesError> {
    let client = &signed_in.client;
    if !query.reacted_to.is_empty() {
        return super::reactions::search(client, query, skip).await;
    }
    let Some(asked) = words::index_query(query) else {
        return Ok(SearchPage::default());
    };
    let found = newest_first(client, &query.scope, asked).await?;
    let mut found = std::pin::pin!(found.skip(skip).peekable());
    let mut hits = Vec::new();
    let mut read = 0_usize;
    while hits.len() < PAGE_HITS && read < PAGE_READS {
        let batch = next_batch(found.as_mut())
            .await
            .map_err(SearchMessagesError::Index)?;
        if batch.is_empty() {
            break;
        }
        read = read.saturating_add(batch.len());
        let checked = batch.iter().map(|found| hit(client, query, found));
        hits.extend(join_all(checked).await.into_iter().flatten());
    }
    let more = found.peek().await.is_some();
    tracing::debug!(hits = hits.len(), read, more, "messages searched");
    Ok(SearchPage {
        hits,
        next: more.then(|| skip.saturating_add(read)),
    })
}

async fn next_batch(
    mut found: Pin<&mut Peekable<futures_util::stream::Skip<FoundStream>>>,
) -> Result<Vec<Found>, SearchError> {
    let mut batch = Vec::with_capacity(BATCH);
    while batch.len() < BATCH
        && let Some(next) = found.next().await
    {
        batch.push(next?);
    }
    Ok(batch)
}

/// What the index finds for `asked` in the rooms of `scope`, newest first over all of them.
async fn newest_first(
    client: &Client,
    scope: &SearchScope,
    asked: String,
) -> Result<FoundStream, SearchMessagesError> {
    let everywhere = client.search_messages(asked.clone());
    let everywhere = match scope {
        SearchScope::Everywhere => everywhere,
        SearchScope::DirectMessages => everywhere
            .only_dm_rooms()
            .await
            .map_err(SearchMessagesError::DirectMessages)?,
        SearchScope::Rooms(rooms) => {
            let rooms = rooms.iter().filter_map(|id| joined(client, id));
            let streams = rooms.map(|room| in_room(&room, asked.clone())).collect();
            return Ok(Box::pin(merged(streams)));
        }
    };
    let pages = everywhere.build();
    Ok(Box::pin(pages.flat_map(|page| {
        futures_util::stream::iter(match page {
            Ok(found) => found.into_iter().map(Ok).collect(),
            Err(error) => vec![Err(SearchError::from(error))],
        })
    })))
}

fn joined(client: &Client, room_id: &str) -> Option<Room> {
    let room = client.get_room(&RoomId::parse(room_id).ok()?)?;
    (room.state() == matrix_sdk::RoomState::Joined).then_some(room)
}

fn in_room(room: &Room, asked: String) -> Peekable<FoundStream> {
    let id = room.room_id().to_owned();
    let pages = room.search_messages(asked);
    let found: FoundStream = Box::pin(pages.flat_map(move |page| {
        let id = id.clone();
        futures_util::stream::iter(match page {
            Ok(page) => page
                .events
                .into_iter()
                .map(|(at, event)| Ok((id.clone(), at, event)))
                .collect(),
            Err(error) => vec![Err(SearchError::from(error))],
        })
    }));
    found.peekable()
}

/// Streams that are each newest first, as one that is.
fn merged(streams: Vec<Peekable<FoundStream>>) -> impl Stream<Item = Result<Found, SearchError>> {
    futures_util::stream::unfold(streams, |mut streams| async move {
        let mut newest = None;
        for (at, stream) in streams.iter_mut().enumerate() {
            let sent = match Pin::new(stream).peek().await {
                Some(Ok((_, sent, _))) => *sent,
                // An error ends the search, so it goes out before anything else.
                Some(Err(_)) => {
                    newest = Some((at, None));
                    break;
                }
                None => continue,
            };
            if newest.is_none_or(|(_, best)| Some(sent) > best) {
                newest = Some((at, Some(sent)));
            }
        }
        let next = streams.get_mut(newest?.0)?.next().await?;
        Some((next, streams))
    })
}

/// The message the index found, when it can be read and matches what the index cannot check.
async fn hit(client: &Client, query: &SearchQuery, found: &Found) -> Option<SearchHit> {
    let (room_id, _, event_id) = found;
    let room = client.get_room(room_id)?;
    let event = load(&room, event_id).await?;
    let said = message_of(&event)?;
    // For an edited message the index names the newest edit; the message is the one it changes.
    let (original, content) = match &said.content.relates_to {
        Some(Relation::Replacement(edit)) => {
            let edited = load(&room, &edit.event_id).await?;
            // The index took it for one, but it may have been read again from the server.
            if !is_valid_edit(&edited, &event) {
                return None;
            }
            let original = message_of(&edited)?;
            (original, edit.new_content.clone())
        }
        _ => (said.clone(), said.content.clone().into()),
    };
    if !matches(query, &original, &content)
        || !answers(client, query, room_id, &original).await
        || client.is_user_ignored(&original.sender).await {
        return None;
    }
    Some(SearchHit {
        room_id: room_id.to_string(),
        event_id: original.event_id.to_string(),
        thread_root: thread_root(&original).map(ToString::to_string),
        sender: name_in(&room, &original.sender).await,
        sent_ms: original.origin_server_ts.get().into(),
        text: content.msgtype.body().to_owned(),
        decryption: sent_as(&event, is_encrypted(&room).await),
        reaction: None,
    })
}

/// `user` by the name they set in `room`, as far as it is known here.
pub(super) async fn name_in(room: &Room, user: &UserId) -> Sender {
    let member = room.get_member_no_sync(user).await.ok().flatten();
    Sender {
        user_id: user.to_string(),
        display_name: member
            .as_ref()
            .and_then(|member| member.display_name())
            .map(ToOwned::to_owned),
        avatar: None,
    }
}

/// The event `event_id`, from the store or, when it is not there, from the server.
async fn load(room: &Room, event_id: &EventId) -> Option<TimelineEvent> {
    room.load_or_fetch_event(event_id, None)
        .await
        .inspect_err(|error| tracing::debug!(%error, "a message that was found could not be read"))
        .ok()
}

/// The message `event` is, unless it is something else, deleted or cannot be decrypted.
pub(crate) fn message_of(event: &TimelineEvent) -> Option<OriginalSyncRoomMessageEvent> {
    match event.raw().deserialize().ok()? {
        AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::RoomMessage(
            SyncRoomMessageEvent::Original(message),
        )) => Some(message),
        _ => None,
    }
}

pub(super) fn thread_root(message: &OriginalSyncRoomMessageEvent) -> Option<&EventId> {
    match &message.content.relates_to {
        Some(Relation::Thread(thread)) => Some(&thread.event_id),
        _ => None,
    }
}

/// The filters the index knows nothing about. `content` is what the message says now.
pub(super) fn matches(
    query: &SearchQuery,
    original: &OriginalSyncRoomMessageEvent,
    content: &RoomMessageEventContentWithoutRelation,
) -> bool {
    (!query.in_thread || thread_root(original).is_some())
        && (query.mentions.is_empty() || mentions_any(content.mentions.as_ref(), &query.mentions))
        && query.has.iter().all(|&held| holds(&content.msgtype, held))
}

fn mentions_any(mentions: Option<&Mentions>, users: &[String]) -> bool {
    mentions.is_some_and(|mentions| {
        mentions.room
            || mentions
                .user_ids
                .iter()
                .any(|mentioned| users.iter().any(|user| user == mentioned.as_str()))
    })
}

fn holds(message: &MessageType, held: Holds) -> bool {
    match held {
        Holds::Link => {
            let body = message.body();
            body.contains("https://") || body.contains("http://")
        }
        Holds::File => matches!(
            message,
            MessageType::File(_)
                | MessageType::Image(_)
                | MessageType::Video(_)
                | MessageType::Audio(_)
        ),
        Holds::Image => matches!(message, MessageType::Image(_)),
        Holds::Video => matches!(message, MessageType::Video(_)),
        Holds::Audio => matches!(message, MessageType::Audio(_)),
    }
}

/// The directory of the index, inside the store's.
const DIRECTORY: &str = "search-index";

/// Written once older messages have been read into the index; its age says how long ago.
const READ_MARKER: &str = "history-read";

/// How long older messages are not read again for. New ones are indexed as they arrive.
const READ_EVERY: Duration = Duration::from_hours(24);

pub(super) fn directory(store: &Path) -> PathBuf {
    store.join(DIRECTORY)
}

/// Where the index of the store at `store` is kept: on disk under the store's passphrase, or
/// in memory for a store without one, as what was said must not lie there in the clear.
pub fn index_store(store: &Path, passphrase: Option<&str>) -> SearchIndexStoreKind {
    passphrase.map_or(SearchIndexStoreKind::InMemory, |passphrase| {
        SearchIndexStoreKind::EncryptedDirectory(directory(store), passphrase.to_owned())
    })
}

/// Read about the last three months of every joined room into the index.
///
/// It goes a request at a time, so that it does not get in the way of anything else, and does
/// nothing when that was done in the last day. Ends when all of it is read.
#[tracing::instrument(name = "search.index_history", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn index_history(signed_in: &SignedIn, store: &Path) {
    let marker = directory(store).join(READ_MARKER);
    let age = std::fs::metadata(&marker)
        .and_then(|found| found.modified())
        .ok()
        .and_then(|read| read.elapsed().ok());
    if age.is_some_and(|age| age < READ_EVERY) {
        tracing::debug!("older messages were read not long ago");
        return;
    }
    let Some(events) = signed_in.client.event_cache() else {
        tracing::warn!("the client keeps no events, so older messages are not read");
        return;
    };
    events
        .run_search_backfill(SearchBackfillStrategy::Foreground)
        .await;
    // Without the marker they are read again at the next start, which costs time only.
    if let Err(error) =
        std::fs::create_dir_all(directory(store)).and_then(|()| std::fs::write(&marker, b""))
    {
        tracing::warn!(%error, "could not note that older messages were read");
    }
}

/// How much the index holds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IndexState {
    /// What it takes on disk, in bytes.
    pub bytes: u64,
    /// Older messages have been read into it with [`index_history`], not only new ones.
    pub history_read: bool,
}

/// How much the index holds. Reads the index's directory, so not for a GUI's own thread.
#[must_use]
pub fn index_state(store: &Path) -> IndexState {
    let directory = directory(store);
    IndexState {
        bytes: size_of(&directory),
        history_read: directory.join(READ_MARKER).exists(),
    }
}

/// The bytes under `directory`; what cannot be read counts as nothing.
fn size_of(directory: &Path) -> u64 {
    let entries = std::fs::read_dir(directory).into_iter().flatten().flatten();
    entries
        .filter_map(|entry| {
            let about = entry.metadata().ok()?;
            Some(if about.is_dir() {
                size_of(&entry.path())
            } else {
                about.len()
            })
        })
        .fold(0, u64::saturating_add)
}

/// Delete the index. It fills again as messages arrive and with [`index_history`].
///
/// # Errors
/// [`ClearIndexError`] when its files cannot be deleted.
#[tracing::instrument(name = "search.clear_index", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn clear_index(signed_in: &SignedIn, store: &Path) -> Result<(), ClearIndexError> {
    for marker in [directory(store).join(READ_MARKER), super::older::marker(store)] {
        match std::fs::remove_file(marker) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return Err(ClearIndexError(error));
            }
            _ => {}
        }
    }
    signed_in
        .client
        .search_index()
        .clear()
        .await
        .map_err(ClearIndexError)
}
