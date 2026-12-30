//! Changes to who is in the calls of the listed rooms that the SDK's room list says nothing of.
//!
//! The SDK's list reports a room again when a sync changes it. Two things change who is in a call
//! without that: a membership runs out, which nobody sends an event for, and a sticky membership
//! (Matrix 2.0 calls) comes or goes, which the SDK keeps apart from the room.

use std::collections::HashMap;
use std::collections::HashSet;
use std::time::Duration;

use futures_util::StreamExt as _;
use futures_util::future::AbortHandle;
use futures_util::future::Either;
use futures_util::future::abortable;
use futures_util::future::select;
use futures_util::stream::FuturesUnordered;
use matrix_sdk::Room;
use matrix_sdk::deserialized_responses::SyncOrStrippedState;
use matrix_sdk::ruma::MilliSecondsSinceUnixEpoch;
use matrix_sdk::ruma::OwnedRoomId;
use matrix_sdk::ruma::events::SyncStateEvent;
use matrix_sdk::ruma::events::call::member::CallMemberEventContent;
use matrix_sdk_base::sticky::StickyEventsUpdate;
use matrix_sdk_ui::eyeball_im::Vector;
use photon_platform::BoxFuture;
use tokio::sync::broadcast::Receiver;

use crate::sticky_members::call_changed;

/// The longest wait for a membership to run out before the clock is read again. A timer stands
/// still while the computer sleeps, and the browser's cannot wait for weeks.
const LONGEST_WAIT: Duration = Duration::from_mins(5);

/// A room whose sticky call memberships changed, and where its next change is heard. `None` when
/// the room is no longer followed.
type StickyChange = Option<(OwnedRoomId, Receiver<StickyEventsUpdate>)>;

/// Watches the calls of the listed rooms.
#[derive(Default)]
pub struct ListedCalls {
    sticky: FuturesUnordered<BoxFuture<'static, StickyChange>>,
    followed: HashMap<OwnedRoomId, StopOnDrop>,
    /// When the first membership of a room's call runs out, in Unix milliseconds.
    lapses: HashMap<OwnedRoomId, u64>,
}

struct StopOnDrop(AbortHandle);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl ListedCalls {
    /// Follow the rooms of `listed`, and no others.
    pub fn follow(&mut self, listed: &Vector<Room>) {
        let ids: HashSet<_> = listed.iter().map(|room| room.room_id()).collect();
        self.followed.retain(|room, _| ids.contains(&**room));
        self.lapses.retain(|room, _| ids.contains(&**room));
        for room in listed {
            if !self.followed.contains_key(room.room_id()) {
                self.hear(room.room_id().to_owned(), room.sticky_events().subscribe());
            }
        }
    }

    /// Wait for the next change in `updates`, the sticky events of `room`.
    fn hear(&mut self, room: OwnedRoomId, mut updates: Receiver<StickyEventsUpdate>) {
        let id = room.clone();
        let (change, stop) = abortable(async move {
            call_changed(&mut updates).await.then_some((id, updates))
        });
        self.sticky.push(Box::pin(async move { change.await.ok().flatten() }));
        // This drops the handle of the wait that just ended, if there was one.
        self.followed.insert(room, StopOnDrop(stop));
    }

    /// Note when the calls of `rooms` next lose somebody by time alone.
    pub async fn time(&mut self, listed: &Vector<Room>, rooms: &[OwnedRoomId]) {
        let rooms: HashSet<_> = rooms.iter().collect();
        for room in listed {
            let Some(id) = rooms.get(&room.room_id().to_owned()) else {
                continue;
            };
            match next_lapse(room).await {
                Some(at_ms) => self.lapses.insert((*id).clone(), at_ms),
                None => self.lapses.remove(*id),
            };
        }
    }

    /// The rooms whose call may have changed, once there are any. Dropping the wait loses nothing.
    pub async fn changed(&mut self) -> Vec<OwnedRoomId> {
        loop {
            let now = now_ms();
            let lapsed = self.lapses.iter().filter(|(_, at_ms)| **at_ms <= now);
            let lapsed: Vec<OwnedRoomId> = lapsed.map(|(room, _)| room.clone()).collect();
            if !lapsed.is_empty() {
                self.lapses.retain(|_, at_ms| *at_ms > now);
                return lapsed;
            }
            let first = self.lapses.values().min().copied();
            let timer = std::pin::pin!(async move {
                match first {
                    Some(at_ms) => {
                        let left = Duration::from_millis(at_ms.saturating_sub(now));
                        matrix_sdk::sleep::sleep(left.min(LONGEST_WAIT)).await;
                    }
                    None => std::future::pending().await,
                }
            });
            // An empty set answers at once, and only `follow` can fill it.
            if self.sticky.is_empty() {
                timer.await;
                continue;
            }
            let change = match select(self.sticky.next(), timer).await {
                Either::Left((change, _)) => change.flatten(),
                Either::Right(_) => None,
            };
            if let Some((room, updates)) = change {
                self.hear(room.clone(), updates);
                return vec![room];
            }
        }
    }
}

/// When the first of the memberships that count in `room`'s call stops counting, by the rule the
/// SDK leaves them out by. Sticky ones are not among them: the SDK says itself when they run out.
async fn next_lapse(room: &Room) -> Option<u64> {
    // This looks at nothing but memory, and few rooms have a call.
    if !room.has_active_room_call() {
        return None;
    }
    let stored = match room.get_state_events_static::<CallMemberEventContent>().await {
        Ok(stored) => stored,
        Err(error) => {
            tracing::warn!(%error, "cannot read when a call's memberships run out");
            return None;
        }
    };
    let mut first: Option<u64> = None;
    for event in &stored {
        let Ok(SyncOrStrippedState::Sync(SyncStateEvent::Original(event))) = event.deserialize()
        else {
            continue;
        };
        let sent = Some(event.origin_server_ts);
        let ends = event.content.active_memberships(sent).into_iter();
        for end in ends.filter_map(|membership| membership.expires_ts(sent)) {
            // It counts up to and including its last millisecond.
            let at_ms = u64::from(end.get()).saturating_add(1);
            first = Some(first.map_or(at_ms, |first| first.min(at_ms)));
        }
    }
    first
}

fn now_ms() -> u64 {
    MilliSecondsSinceUnixEpoch::now().get().into()
}
