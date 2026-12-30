//! Which threads have replies the account has not read, in every room.
//!
//! The unread counts of a room leave its threads out: with threads shown apart, a reply in one
//! is not a message of the room. [`UnreadThreadsWatch`] hears the replies as sync brings them and
//! marks the threads that this account took part in, until the thread is read on any device.
//! The marks are kept in the client's own store, ids only, so they last over a restart.
//!
//! Reading the room does not clear them. Photon sends a receipt for the whole room then, but
//! nobody saw the replies.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

use futures_channel::mpsc::UnboundedReceiver;
use futures_channel::mpsc::UnboundedSender;
use futures_channel::mpsc::unbounded;
use futures_util::StreamExt as _;
use matrix_sdk::Client;
use matrix_sdk::Room;
use matrix_sdk::RoomState;
use matrix_sdk::event_handler::EventHandlerDropGuard;
use matrix_sdk::ruma::EventId;
use matrix_sdk::ruma::MilliSecondsSinceUnixEpoch;
use matrix_sdk::ruma::OwnedEventId;
use matrix_sdk::ruma::OwnedRoomId;
use matrix_sdk::ruma::RoomId;
use matrix_sdk::ruma::api::client::receipt::create_receipt::v3::ReceiptType as SendReceiptType;
use matrix_sdk::ruma::events::AnySyncTimelineEvent;
use matrix_sdk::ruma::events::SyncEphemeralRoomEvent;
use matrix_sdk::ruma::events::receipt::ReceiptEventContent;
use matrix_sdk::ruma::events::receipt::ReceiptThread;
use matrix_sdk::ruma::events::receipt::ReceiptType;
use matrix_sdk::ruma::serde::Raw;
use photon_platform::ui_wake;
use serde::Deserialize;
use serde::Serialize;

use crate::notified::MESSAGE_TYPES;
use crate::rooms::TaskGuard;
use crate::rooms::spawn_guarded;
use crate::threads::Newest;
use crate::threads::last_read;
use crate::threads::took_part;

/// Where the marks are kept in the client's store.
const KEPT: &[u8] = photon_types::extension_name!("unread_threads").as_bytes();
/// How many threads are remembered as this account's or not, before asking anew. Each costs a
/// request once, and anyone in a room can start threads.
const MOST_KNOWN: usize = 2_000;

/// The threads with replies not read yet: the event ids of their first messages, by room.
pub type UnreadThreads = BTreeMap<String, BTreeSet<String>>;

/// The newest reply of a thread that was not read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Reply {
    event_id: OwnedEventId,
    sent: MilliSecondsSinceUnixEpoch,
}

type Marks = BTreeMap<OwnedRoomId, BTreeMap<OwnedEventId, Reply>>;

#[derive(Debug, Default)]
struct State {
    marks: Marks,
    /// The marks are not what was last told.
    changed: bool,
}

impl State {
    /// The unread threads, when they changed since the last call.
    fn told(&mut self) -> Option<UnreadThreads> {
        std::mem::take(&mut self.changed).then(|| {
            let told = self.marks.iter().map(|(room, threads)| {
                let threads = threads.keys().map(ToString::to_string).collect();
                (room.to_string(), threads)
            });
            told.collect()
        })
    }

    fn mark(&mut self, room: OwnedRoomId, thread: OwnedEventId, reply: Reply) {
        let threads = self.marks.entry(room).or_default();
        self.changed |= !threads.contains_key(&thread);
        threads.insert(thread, reply);
    }

    /// Take the mark off the thread `thread`, if `read` says that its newest reply was read.
    fn clear(
        &mut self,
        room: &RoomId,
        thread: &EventId,
        read: impl FnOnce(&Reply) -> bool,
    ) -> bool {
        let Some(threads) = self.marks.get_mut(room) else {
            return false;
        };
        if !threads.get(thread).is_some_and(read) {
            return false;
        }
        threads.remove(thread);
        if threads.is_empty() {
            self.marks.remove(room);
        }
        self.changed = true;
        true
    }
}

/// What sync brought, in its order.
enum Heard {
    Reply {
        room: Room,
        thread: OwnedEventId,
        reply: Reply,
        own: bool,
    },
    /// This account read a thread up to an event, at a time.
    Read {
        room: OwnedRoomId,
        thread: OwnedEventId,
        event: OwnedEventId,
        at: Option<MilliSecondsSinceUnixEpoch>,
    },
    /// The marks changed otherwise and are to be kept.
    Keep,
}

/// The unread threads of one session. Drop it to stop listening.
pub struct UnreadThreadsWatch {
    client: Client,
    state: Arc<Mutex<State>>,
    heard: UnboundedSender<Heard>,
    _handlers: [EventHandlerDropGuard; 2],
    _task: TaskGuard,
}

impl std::fmt::Debug for UnreadThreadsWatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UnreadThreadsWatch").finish_non_exhaustive()
    }
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl UnreadThreadsWatch {
    /// Listen to every room of `client`. Start it before the first sync.
    #[must_use]
    pub fn start(client: &Client) -> Self {
        let state = Arc::new(Mutex::new(State::default()));
        let (heard, inbox) = unbounded();
        let replies = heard.clone();
        let replies =
            client.add_event_handler(move |raw: Raw<AnySyncTimelineEvent>, room: Room| {
                // Sync waits for its handlers, so what takes long is left to the task.
                if let Some(reply) = reply_in(&raw, room) {
                    let _ = replies.unbounded_send(reply);
                }
                std::future::ready(())
            });
        let reads = heard.clone();
        let reads = client.add_event_handler(
            move |event: SyncEphemeralRoomEvent<ReceiptEventContent>, room: Room| {
                for read in reads_in(&event.content, &room) {
                    let _ = reads.unbounded_send(read);
                }
                std::future::ready(())
            },
        );
        Self {
            _handlers: [
                client.event_handler_drop_guard(replies),
                client.event_handler_drop_guard(reads),
            ],
            _task: spawn_guarded(follow(client.clone(), Arc::clone(&state), inbox)),
            client: client.clone(),
            state,
            heard,
        }
    }

    /// The unread threads, when they changed since the last call. Never blocks.
    #[must_use]
    pub fn try_next(&self) -> Option<UnreadThreads> {
        lock(&self.state).told()
    }

    /// The thread `thread` in `room_id` was opened here: its mark goes without waiting for the
    /// homeserver to say so.
    pub fn opened(&self, room_id: &str, thread: &str) {
        let (Ok(room), Ok(thread)) = (RoomId::parse(room_id), EventId::parse(thread)) else {
            return;
        };
        if lock(&self.state).clear(&room, &thread, |_| true) {
            let _ = self.heard.unbounded_send(Heard::Keep);
        }
    }

    /// Mark every thread of `room_id` read, up to its newest reply. The receipts are `private`
    /// when nobody is to see them.
    ///
    /// # Errors
    ///
    /// When a receipt does not go out; those before it did.
    pub fn read_all(
        &self,
        room_id: &str,
        private: bool,
    ) -> impl Future<Output = matrix_sdk::Result<()>> + use<> {
        let room = RoomId::parse(room_id).ok();
        let read = room.as_ref().and_then(|room| {
            let mut state = lock(&self.state);
            let read = state.marks.remove(room);
            state.changed |= read.is_some();
            read
        });
        if read.is_some() {
            let _ = self.heard.unbounded_send(Heard::Keep);
        }
        let room = room.and_then(|room| self.client.get_room(&room));
        async move {
            let Some(room) = room else {
                return Ok(());
            };
            for (thread, reply) in read.unwrap_or_default() {
                let kind = if private {
                    SendReceiptType::ReadPrivate
                } else {
                    SendReceiptType::Read
                };
                room.send_single_receipt(kind, ReceiptThread::Thread(thread), reply.event_id)
                    .await?;
            }
            Ok(())
        }
    }
}

/// The reply in a thread that `raw` is, if it is one. What it says is not needed, so one that
/// cannot be decrypted counts too: the relation is never encrypted.
fn reply_in(raw: &Raw<AnySyncTimelineEvent>, room: Room) -> Option<Heard> {
    #[derive(Deserialize)]
    struct Message {
        #[serde(rename = "type")]
        kind: String,
        event_id: OwnedEventId,
        sender: String,
        origin_server_ts: MilliSecondsSinceUnixEpoch,
        content: Content,
    }
    #[derive(Deserialize)]
    struct Content {
        #[serde(rename = "m.relates_to")]
        relation: Relation,
    }
    #[derive(Deserialize)]
    struct Relation {
        rel_type: String,
        event_id: OwnedEventId,
    }
    let event = raw.deserialize_as_unchecked::<Message>().ok()?;
    let Relation { rel_type, event_id } = event.content.relation;
    (rel_type == "m.thread" && MESSAGE_TYPES.contains(&event.kind.as_str())).then(|| Heard::Reply {
        own: event.sender == room.own_user_id().as_str(),
        room,
        thread: event_id,
        reply: Reply {
            event_id: event.event_id,
            sent: event.origin_server_ts,
        },
    })
}

/// The threads of `room` that `receipts` say this account read.
fn reads_in(receipts: &ReceiptEventContent, room: &Room) -> Vec<Heard> {
    let mut reads = Vec::new();
    for (event, kinds) in &receipts.0 {
        for kind in [ReceiptType::Read, ReceiptType::ReadPrivate] {
            let own = kinds
                .get(&kind)
                .and_then(|users| users.get(room.own_user_id()));
            if let Some(receipt) = own
                && let ReceiptThread::Thread(thread) = &receipt.thread
            {
                reads.push(Heard::Read {
                    room: room.room_id().to_owned(),
                    thread: thread.clone(),
                    event: event.clone(),
                    at: receipt.ts,
                });
            }
        }
    }
    reads
}

#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn follow(client: Client, state: Arc<Mutex<State>>, mut inbox: UnboundedReceiver<Heard>) {
    bring_back(&client, &state).await;
    // Whether this account took part in a thread.
    let mut known = HashMap::new();
    while let Some(heard) = inbox.next().await {
        let changed = match heard {
            Heard::Keep => true,
            Heard::Read {
                room,
                thread,
                event,
                at,
            } => lock(&state).clear(&room, &thread, |reply| {
                reply.event_id == event || at.is_some_and(|at| at >= reply.sent)
            }),
            Heard::Reply {
                room,
                thread,
                own: true,
                ..
            } => {
                let read = lock(&state).clear(room.room_id(), &thread, |_| true);
                remember(&mut known, thread, true);
                read
            }
            Heard::Reply {
                room,
                thread,
                reply,
                ..
            } => {
                let news = is_mine(&room, &thread, &mut known).await
                    && is_unread(&room, &thread, &reply).await;
                if news {
                    lock(&state).mark(room.room_id().to_owned(), thread, reply);
                }
                news
            }
        };
        if changed {
            ui_wake::request();
            let marks = lock(&state).marks.clone();
            keep(&client, &marks).await;
        }
    }
}

fn remember(known: &mut HashMap<OwnedEventId, bool>, thread: OwnedEventId, mine: bool) {
    if known.len() >= MOST_KNOWN {
        known.clear();
    }
    known.insert(thread, mine);
}

/// Whether this account started the thread `thread` or answered in it. The homeserver is asked
/// once: later answers of its own are heard.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn is_mine(
    room: &Room,
    thread: &OwnedEventId,
    known: &mut HashMap<OwnedEventId, bool>,
) -> bool {
    if let Some(mine) = known.get(thread) {
        return *mine;
    }
    match room.event(thread, None).await {
        Ok(first) => {
            let started = first.sender().is_some_and(|by| by == room.own_user_id());
            let mine = started || took_part(&first);
            remember(known, thread.clone(), mine);
            mine
        }
        Err(error) => {
            // The next reply asks again.
            tracing::debug!(%error, "whose thread was answered is not known");
            false
        }
    }
}

/// Whether no device of this account had read past `reply` when it came: it may have been
/// written long ago, before a gap in the connection.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn is_unread(room: &Room, thread: &EventId, reply: &Reply) -> bool {
    let newest = Newest {
        own: false,
        id: Some(reply.event_id.to_string()),
        at: Some(reply.sent),
    };
    newest.is_unread(&last_read(room, thread).await)
}

/// The marks kept by the start before, of the rooms this account is still in.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn bring_back(client: &Client, state: &Mutex<State>) {
    let kept = match client.state_store().get_custom_value(KEPT).await {
        Ok(Some(kept)) => kept,
        Ok(None) => return,
        Err(error) => {
            tracing::warn!(%error, "the unread threads kept were not read");
            return;
        }
    };
    let mut marks: Marks = match serde_json::from_slice(&kept) {
        Ok(marks) => marks,
        Err(error) => {
            tracing::warn!(%error, "the unread threads kept make no sense");
            return;
        }
    };
    marks.retain(|room, _| {
        let room = client.get_room(room);
        room.is_some_and(|room| room.state() == RoomState::Joined)
    });
    if marks.is_empty() {
        return;
    }
    let mut state = lock(state);
    state.marks = marks;
    state.changed = true;
    drop(state);
    ui_wake::request();
}

#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn keep(client: &Client, marks: &Marks) {
    let marks = match serde_json::to_vec(marks) {
        Ok(marks) => marks,
        Err(error) => {
            tracing::warn!(%error, "the unread threads were not written down");
            return;
        }
    };
    if let Err(error) = client.state_store().set_custom_value(KEPT, marks).await {
        tracing::warn!(%error, "the unread threads were not kept");
    }
}
