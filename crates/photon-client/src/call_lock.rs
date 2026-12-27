//! The lock on a room's call ([`photon_matrixrtc::call_lock`]), read from the homeserver.
//!
//! Sync does not hand out state of our own when a room is first read, so it is asked for: once
//! at the start, and again whenever sync tells of a new lock or of somebody joining or leaving
//! the call. The asking runs beside the readers, because those may give up a wait at any time.

use std::time::Duration;

use futures_channel::mpsc::UnboundedReceiver;
use futures_channel::mpsc::unbounded;
use futures_util::StreamExt as _;
use futures_util::future::Either;
use futures_util::future::select;
use matrix_sdk::Room;
use matrix_sdk::config::RequestConfig;
use matrix_sdk::event_handler::EventHandlerDropGuard;
use matrix_sdk::ruma::api::client::state::get_state_event_for_key;
use matrix_sdk::ruma::api::error::ErrorKind;
use matrix_sdk::ruma::events::AnySyncStateEvent;
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::serde::Raw;
use photon_matrixrtc::call_lock;
use photon_matrixrtc::membership::MEMBERSHIP_EVENT_TYPES;
use serde_json::Value;
use serde_json::json;
use tokio::sync::Mutex;
use tokio::sync::watch;

use crate::rooms::TaskGuard;
use crate::rooms::spawn_guarded;

/// How long the homeserver may take to answer. The call waits this long at most to learn that
/// it is locked.
const PATIENCE: Duration = Duration::from_secs(5);
/// How long after a failed try the next one is.
const TRY_AGAIN: Duration = Duration::from_secs(15);
/// How long people may join and leave after an answer before the next question. In a call of
/// hundreds each of them would ask at each of the others' joins.
const REST: Duration = Duration::from_secs(2);

/// Why the homeserver is asked again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wake {
    /// Sync told of a new lock.
    Lock,
    /// Somebody joined or left the call. Sync may have left out a new lock before it.
    Members,
}

/// Why the lock on a call was not changed.
#[derive(Debug, thiserror::Error)]
pub enum CallLockError {
    #[error("the client does not know the room")]
    UnknownRoom,
    #[error("the homeserver did not take the lock")]
    Request(#[from] matrix_sdk::Error),
}

/// What is known of a lock: `None` until the homeserver was asked, then its content if there
/// is one.
type Known = Option<Option<Value>>;

/// Follows the lock on one room's call. Drop it to stop.
pub struct LockWatch {
    known: watch::Sender<Known>,
    /// Whoever waits for a change hears each once.
    changes: Mutex<watch::Receiver<Known>>,
    _task: TaskGuard,
    _handler: EventHandlerDropGuard,
}

impl LockWatch {
    #[must_use]
    pub fn start(room: &Room) -> Self {
        let (wake, wakes) = unbounded();
        let client = room.client();
        let handler = client.add_room_event_handler(
            room.room_id(),
            move |raw: Raw<AnySyncStateEvent>| {
                let wake = wake.clone();
                async move {
                    if let Some(why) = may_change_the_lock(&raw) {
                        // The watch was dropped; its handler goes with it.
                        let _ = wake.unbounded_send(why);
                    }
                }
            },
        );
        let (known, changes) = watch::channel(None);
        Self {
            _task: spawn_guarded(follow(room.clone(), known.clone(), wakes)),
            _handler: client.event_handler_drop_guard(handler),
            known,
            changes: Mutex::new(changes),
        }
    }

    /// The lock as a state event, once the homeserver was asked; `None` when there is none.
    pub async fn event(&self) -> Option<Value> {
        let mut known = self.known.subscribe();
        let content = known.wait_for(Option::is_some).await.ok()?.clone()??;
        Some(json!({
            "type": call_lock::event_type(),
            "state_key": "",
            // Who wrote it, and when, does not matter: the homeserver let them.
            "sender": "",
            "origin_server_ts": 0,
            "content": content,
        }))
    }

    /// Resolves once the lock changed.
    pub async fn changed(&self) {
        if self.changes.lock().await.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }

    /// This device wrote `content`, and the homeserver took it.
    pub fn wrote(&self, content: Value) {
        self.known.send_replace(Some(Some(content)));
    }
}

fn may_change_the_lock(raw: &Raw<AnySyncStateEvent>) -> Option<Wake> {
    let event_type = raw.get_field::<String>("type").ok().flatten()?;
    if event_type == call_lock::event_type() {
        Some(Wake::Lock)
    } else if MEMBERSHIP_EVENT_TYPES.contains(&event_type.as_str()) {
        Some(Wake::Members)
    } else {
        None
    }
}

/// Waits until the homeserver is to be asked again: at once for a new lock, and for people who
/// joined or left once [`REST`] is over. After a failed try it does so by itself in the end.
/// `false` when nobody follows the lock any more.
async fn woken(wakes: &mut UnboundedReceiver<Wake>, failed: bool) -> bool {
    let mut rest = std::pin::pin!(matrix_sdk::sleep::sleep(REST));
    let mut members = false;
    loop {
        match select(wakes.next(), rest.as_mut()).await {
            Either::Left((None, _)) => return false,
            Either::Left((Some(Wake::Lock), _)) => return true,
            Either::Left((Some(Wake::Members), _)) => members = true,
            Either::Right(_) => break,
        }
    }
    if members {
        return true;
    }
    if !failed {
        return wakes.next().await.is_some();
    }
    let later = std::pin::pin!(matrix_sdk::sleep::sleep(TRY_AGAIN));
    match select(wakes.next(), later).await {
        Either::Left((wake, _)) => wake.is_some(),
        Either::Right(_) => true,
    }
}

/// Asks for the lock now and after each of `wakes`.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are not Send in the browser, where nothing needs them to be"
    )
)]
async fn follow(room: Room, known: watch::Sender<Known>, mut wakes: UnboundedReceiver<Wake>) {
    loop {
        // One answer serves every wake so far.
        while wakes.try_recv().is_ok() {}
        let answer = read(&room).await;
        let failed = answer.is_err();
        match answer {
            Ok(lock) => {
                known.send_if_modified(|known| {
                    let changed = known.as_ref() != Some(&lock);
                    *known = Some(lock);
                    changed
                });
            }
            Err(error) => {
                tracing::warn!(%error, "whether the room's call is locked was not read");
                // What was known stands. A call must not wait for ever to hear who is in it.
                known.send_if_modified(|known| {
                    let first = known.is_none();
                    known.get_or_insert(None);
                    first
                });
            }
        }
        if !woken(&mut wakes, failed).await {
            return;
        }
    }
}

#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are not Send in the browser, where nothing needs them to be"
    )
)]
async fn read(room: &Room) -> Result<Option<Value>, matrix_sdk::HttpError> {
    let request = get_state_event_for_key::v3::Request::new(
        room.room_id().to_owned(),
        StateEventType::from(call_lock::event_type()),
        String::new(),
    );
    let once = RequestConfig::new().disable_retry().timeout(PATIENCE);
    match room.client().send(request).with_request_config(once).await {
        Ok(answer) => Ok(serde_json::from_str(answer.event_or_content.get()).ok()),
        // The room's calls were never locked.
        Err(error) if matches!(error.client_api_error_kind(), Some(ErrorKind::NotFound)) => {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}
