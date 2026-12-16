//! The bridge for read receipts, through the core's `TimelineApi`: while a room is open and the
//! app has focus, the core marks its latest event read, so the room's unread counts clear in
//! the room list. The core decides what to send and when to retry; this bridge only asks, once
//! per frame, with the real clock, and mirrors the outcome into [`ReadReceiptState`].

use std::time::Duration;

use bevy::prelude::*;
use photon_api::Millis;
use photon_api::timeline::{MarkRead, TimelineApi, TimelineError};

use super::{AuthState, BridgeSet, ClientHandle};
use crate::client_port::ClientPortError;
use crate::runtime::AsyncBridge;

/// Where marking the open room read stands, as the core's `TimelineVm` says.
#[derive(Resource, Debug, Default)]
pub struct ReadReceiptState {
    /// The room this state is about; it starts afresh whenever another room opens.
    pub room_id: Option<String>,
    /// The latest event the homeserver took a receipt for.
    pub marked: Option<String>,
    pub error: Option<ClientPortError>,
    /// When a failed receipt may be tried again, on the real clock; `None` when none failed.
    pub retry_due: Option<Duration>,
}

/// The read receipt bridge's systems. Run after [`BridgeSet`].
#[derive(Debug, Default, Clone, Copy)]
pub struct ReadReceiptBridgePlugin;

impl Plugin for ReadReceiptBridgePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ReadReceiptState>()
            .add_systems(Update, mark_open_room_read.after(BridgeSet));
    }
}

fn millis(elapsed: Duration) -> Millis {
    Millis(u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX))
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value, clippy::too_many_arguments)]
#[tracing::instrument(name = "client_bridge.mark_read", skip_all)]
fn mark_open_room_read(
    auth: Res<AuthState>,
    windows: Query<&Window>,
    mut receipts: ResMut<ReadReceiptState>,
    client: Res<ClientHandle>,
    bridge: Res<AsyncBridge>,
    time: Res<Time<Real>>,
    next: Option<ResMut<crate::redraw::NextFrame>>,
) {
    let signed_in = matches!(*auth, AuthState::SignedIn(_));
    let core = client.core();
    let vm = core.timeline().snapshot();
    let room_id = vm
        .room
        .as_ref()
        .map(|room| room.as_str().to_owned())
        .filter(|_| signed_in);
    let marked = vm
        .read_up_to
        .as_ref()
        .map(|event| event.as_str().to_owned());
    if receipts.room_id != room_id {
        *receipts = ReadReceiptState {
            room_id: room_id.clone(),
            ..ReadReceiptState::default()
        };
    }
    if receipts.marked != marked {
        receipts.marked = marked;
    }
    if receipts.error.is_some() != vm.receipt_failed {
        receipts.error = vm.receipt_failed.then(|| ClientPortError::Failed {
            operation: "Marking a room read",
            source: Box::new(TimelineError::Failed {
                operation: "Marking a room read",
            }),
        });
    }
    if room_id.is_none() {
        return;
    }
    // Messages that arrive while the app is in the background stay unread until it is back.
    let seen = windows.is_empty() || windows.iter().any(|window| window.focused);
    if !seen {
        return;
    }
    let now = time.elapsed();
    match core.mark_read(millis(now)) {
        MarkRead::Nothing => {}
        MarkRead::Wait(due) => {
            let due = Duration::from_millis(due.0);
            receipts.retry_due = Some(due);
            if let Some(mut next) = next {
                // Wake for the retry even if nothing else happens until then.
                next.within(due.saturating_sub(now));
            }
        }
        MarkRead::Send(sending) => {
            receipts.retry_due = None;
            bridge.spawn(sending, |(), _| {});
        }
    }
}
