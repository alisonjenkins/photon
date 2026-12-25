//! A state event of ours in a room, under our own namespace, and when it changes.
//!
//! Sync brings its changes, but not one that was there before: the server is not asked for state
//! events it does not know. So each change only wakes, and the event is read from the homeserver.

use futures_channel::mpsc::UnboundedReceiver;
use futures_channel::mpsc::unbounded;
use futures_util::StreamExt as _;
use matrix_sdk::HttpError;
use matrix_sdk::Room;
use matrix_sdk::event_handler::EventHandlerDropGuard;
use matrix_sdk::ruma::api::client::state::get_state_event_for_key;
use matrix_sdk::ruma::api::error::ErrorKind;
use matrix_sdk::ruma::events::AnySyncStateEvent;
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::serde::Raw;
use serde_json::Value;

/// What says who may change the state of a room.
const POWER_LEVELS: &str = "m.room.power_levels";

/// Follows one state event of a room, with an empty state key.
pub struct RoomExtension {
    room: Room,
    event_type: String,
    wakes: UnboundedReceiver<()>,
    _handler: EventHandlerDropGuard,
}

impl RoomExtension {
    /// Hears from now on when the event of this type, or who may change it, changes in `room`.
    pub fn follow(room: &Room, event_type: String) -> Self {
        let (wake, wakes) = unbounded();
        let client = room.client();
        let ours = event_type.clone();
        let handle =
            client.add_room_event_handler(room.room_id(), move |raw: Raw<AnySyncStateEvent>| {
                let kind = raw.get_field::<String>("type").ok().flatten();
                if kind.is_some_and(|kind| kind == POWER_LEVELS || kind == ours) {
                    // Closed once nobody follows; the handler goes with it.
                    let _ = wake.unbounded_send(());
                }
                std::future::ready(())
            });
        Self {
            room: room.clone(),
            event_type,
            wakes,
            _handler: client.event_handler_drop_guard(handle),
        }
    }

    /// Resolves after the next change, once for several that came together.
    pub async fn changed(&mut self) {
        if self.wakes.next().await.is_none() {
            // The handler is ours, so it is there while this is.
            std::future::pending::<()>().await;
        }
        while self.wakes.try_recv().is_ok() {}
    }

    /// The content of the event, as the homeserver has it now; `None` where the room has none.
    #[cfg_attr(
        target_arch = "wasm32",
        allow(
            clippy::future_not_send,
            reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
        )
    )]
    pub async fn read(&self) -> Result<Option<Value>, HttpError> {
        let request = get_state_event_for_key::v3::Request::new(
            self.room.room_id().to_owned(),
            StateEventType::from(self.event_type.as_str()),
            String::new(),
        );
        match self.room.client().send(request).await {
            Ok(response) => Ok(serde_json::from_str(response.event_or_content.get()).ok()),
            Err(error) if matches!(error.client_api_error_kind(), Some(ErrorKind::NotFound)) => {
                Ok(None)
            }
            Err(error) => {
                tracing::warn!(%error, event_type = self.event_type, "a state event of ours was not read");
                Err(error)
            }
        }
    }
}
