#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]
//! Dropping the watched room's presence task stops it. A watch that never hears from its
//! membership source ends once it is dropped. No GUI, no homeserver, no network.

use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use elementium_platform::BoxFuture;
use elementium_platform::call_media::ParticipantId;
use photon_core::call::participants::{CallMemberSource, SyncParticipants};
use photon_core::call::presence_feed::{PresenceFeed, PresenceWatcher, RoomParticipants};
use serde_json::Value;

const ROOM: &str = "!room:example.org";

/// A membership source that never answers.
struct Silent;

impl CallMemberSource for Silent {
    fn events(&self) -> BoxFuture<'_, Result<Vec<Value>, String>> {
        Box::pin(std::future::pending())
    }

    fn changed(&self) -> BoxFuture<'_, bool> {
        Box::pin(std::future::pending())
    }
}

struct SilentFeed;

impl PresenceFeed for SilentFeed {
    fn watch(&self, _room_id: &str) -> Result<RoomParticipants, String> {
        Ok(SyncParticipants {
            source: Box::new(Silent),
            own: ParticipantId {
                user_id: "@alice:example.org".to_owned(),
                device_id: "DEVICE_A".to_owned(),
            },
        })
    }
}

#[test]
fn stopping_the_watch_ends_its_task() {
    let spawned: Arc<Mutex<Vec<BoxFuture<'static, ()>>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&spawned);
    let spawn = move |future: BoxFuture<'static, ()>| {
        sink.lock().expect("lock").push(future);
    };
    let mut watcher = PresenceWatcher::new(Arc::new(SilentFeed));

    assert!(watcher.follow(Some(ROOM), Some(&spawn)));
    assert!(watcher.follow(None, None), "the room is no longer wanted");

    let mut task = spawned
        .lock()
        .expect("lock")
        .pop()
        .expect("the watch was spawned");
    let mut cx = Context::from_waker(Waker::noop());
    assert!(
        matches!(task.as_mut().poll(&mut cx), Poll::Ready(())),
        "the watch task ends once its watcher is dropped"
    );
}
