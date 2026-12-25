#![cfg(feature = "fake")]
#![allow(clippy::arithmetic_side_effects, clippy::expect_used, clippy::panic)]
//! Which room's call the presence feed watches: the count it reads for the open room, what
//! switching rooms does, and that a watch with nothing changing reads nothing more. No GUI,
//! no homeserver.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use photon_matrixrtc::membership_send::{JoinParams, join_content};
use photon_matrixrtc::topic::CallTopic;
use photon_platform::BoxFuture;
use photon_platform::call_media::ParticipantId;
use photon_core::call::participants::{CallMemberSource, SyncParticipants};
use photon_core::call::presence_feed::{
    PresenceFeed, PresenceReading, PresenceWatcher, RoomParticipants,
};
use serde_json::{Value, json};

const TYPE: &str = "org.matrix.msc3401.call.member";
const LIFETIME_MS: u64 = 14_400_000;
const ROOM: &str = "!room:example.test";
const OTHER: &str = "!other:example.test";

fn id(user: &str, device: &str) -> ParticipantId {
    ParticipantId {
        user_id: user.to_owned(),
        device_id: device.to_owned(),
    }
}

fn member(user: &str, device: &str) -> Value {
    member_about(user, device, None)
}

fn now_ms() -> u64 {
    u64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("after 1970")
            .as_millis(),
    )
    .expect("fits")
}

fn member_about(user: &str, device: &str, topic: Option<&CallTopic>) -> Value {
    let content = join_content(&JoinParams {
        user_id: user,
        device_id: device,
        livekit_service_url: "https://sfu.example.test",
        livekit_alias: "!room:example.test",
        intent: "video",
        expires_ms: LIFETIME_MS,
        topic,
        music: false,
    });
    json!({
        "type": TYPE,
        "state_key": format!("_{user}_{device}_m.call"),
        "sender": user,
        "origin_server_ts": now_ms(),
        "content": content,
    })
}

type Rooms = Vec<(String, Vec<Value>)>;

/// Membership state a test scripts per room. Each change wakes every watch, as a sync does.
#[derive(Clone)]
struct ScriptedState {
    rooms: Arc<Mutex<Rooms>>,
    wake: Arc<tokio::sync::watch::Sender<()>>,
    reads: Arc<AtomicUsize>,
    watches: Arc<AtomicUsize>,
}

impl Default for ScriptedState {
    fn default() -> Self {
        Self {
            rooms: Arc::default(),
            wake: Arc::new(tokio::sync::watch::channel(()).0),
            reads: Arc::default(),
            watches: Arc::default(),
        }
    }
}

impl ScriptedState {
    fn set(&self, room_id: &str, events: Vec<Value>) {
        {
            let mut rooms = self.rooms.lock().expect("lock");
            rooms.retain(|(room, _)| room != room_id);
            rooms.push((room_id.to_owned(), events));
        }
        self.wake.send_replace(());
    }

    fn reads(&self) -> usize {
        self.reads.load(Ordering::SeqCst)
    }

    fn watches(&self) -> usize {
        self.watches.load(Ordering::SeqCst)
    }
}

struct ScriptedRoom {
    state: ScriptedState,
    room_id: String,
    wakes: tokio::sync::Mutex<tokio::sync::watch::Receiver<()>>,
}

impl CallMemberSource for ScriptedRoom {
    fn events(&self) -> BoxFuture<'_, Result<Vec<Value>, String>> {
        self.state.reads.fetch_add(1, Ordering::SeqCst);
        let events = self
            .state
            .rooms
            .lock()
            .expect("lock")
            .iter()
            .find(|(room, _)| *room == self.room_id)
            .map(|(_, events)| events.clone())
            .unwrap_or_default();
        Box::pin(async move { Ok(events) })
    }

    fn changed(&self) -> BoxFuture<'_, bool> {
        Box::pin(async move { self.wakes.lock().await.changed().await.is_ok() })
    }
}

impl PresenceFeed for ScriptedState {
    fn watch(&self, room_id: &str) -> Result<RoomParticipants, String> {
        self.watches.fetch_add(1, Ordering::SeqCst);
        let mut wakes = self.wake.subscribe();
        wakes.mark_unchanged();
        Ok(SyncParticipants {
            source: Box::new(ScriptedRoom {
                state: self.clone(),
                room_id: room_id.to_owned(),
                wakes: tokio::sync::Mutex::new(wakes),
            }),
            own: id("@me:example.test", "MINE"),
        })
    }
}

fn watcher(feed: &ScriptedState) -> PresenceWatcher {
    PresenceWatcher::new(Arc::new(feed.clone()))
}

fn run(future: BoxFuture<'static, ()>) {
    tokio::spawn(future);
}

/// Follow `wanted` and let the watch task run.
async fn follow(watcher: &mut PresenceWatcher, wanted: Option<&str>) -> bool {
    let moved = watcher.follow(wanted, Some(&run));
    settle().await;
    moved
}

/// Lets every ready task run, then waits for the watch to be idle.
async fn settle() {
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
}

fn reading(room: &str, people: usize) -> PresenceReading {
    PresenceReading {
        room_id: room.to_owned(),
        people,
        topic: None,
    }
}

#[tokio::test(start_paused = true)]
async fn switching_rooms_drops_the_old_count_and_reads_the_new_room() {
    let feed = ScriptedState::default();
    feed.set(ROOM, vec![member("@amy:example.test", "A1")]);
    feed.set(
        OTHER,
        vec![
            member("@bob:example.test", "B1"),
            member("@cy:example.test", "C1"),
        ],
    );
    let mut watcher = watcher(&feed);
    assert!(follow(&mut watcher, Some(ROOM)).await);
    assert_eq!(watcher.reading(), Some(reading(ROOM, 1)));

    assert!(follow(&mut watcher, Some(OTHER)).await, "the watch moved");
    assert_eq!(watcher.reading(), Some(reading(OTHER, 2)));

    assert!(follow(&mut watcher, None).await);
    assert_eq!(watcher.reading(), None, "no open room, no presence");
}

#[tokio::test(start_paused = true)]
async fn an_open_room_with_no_membership_change_is_not_read_again() {
    let feed = ScriptedState::default();
    feed.set(ROOM, vec![member("@amy:example.test", "A1")]);
    let mut watcher = watcher(&feed);
    follow(&mut watcher, Some(ROOM)).await;
    assert_eq!(watcher.reading(), Some(reading(ROOM, 1)));

    let settled = feed.reads();
    for _ in 0..50 {
        assert!(!follow(&mut watcher, Some(ROOM)).await);
    }
    assert_eq!(
        feed.reads(),
        settled,
        "the feed read again with nothing changed"
    );
    assert_eq!(feed.watches(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_room_still_loading_its_messages_is_watched_and_kept_once_it_opens() {
    let feed = ScriptedState::default();
    feed.set(
        ROOM,
        vec![
            member("@amy:example.test", "A1"),
            member("@bob:example.test", "B1"),
        ],
    );
    let mut watcher = watcher(&feed);
    // The same room wanted while it opens and after it has opened.
    follow(&mut watcher, Some(ROOM)).await;
    assert_eq!(watcher.reading(), Some(reading(ROOM, 2)));

    let settled = feed.reads();
    assert!(!follow(&mut watcher, Some(ROOM)).await);
    assert_eq!(watcher.reading(), Some(reading(ROOM, 2)));
    assert_eq!(feed.reads(), settled, "the watch started again on open");
    assert_eq!(feed.watches(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_membership_change_is_read_and_a_stale_room_is_never_returned() {
    let feed = ScriptedState::default();
    feed.set(ROOM, vec![member("@amy:example.test", "A1")]);
    let mut watcher = watcher(&feed);
    follow(&mut watcher, Some(ROOM)).await;
    feed.set(
        ROOM,
        vec![
            member("@amy:example.test", "A1"),
            member("@bob:example.test", "B1"),
        ],
    );
    settle().await;
    assert_eq!(watcher.reading(), Some(reading(ROOM, 2)));

    // The other room has not read yet, so nothing shows for it, and not the old room's count.
    watcher.follow(Some(OTHER), None);
    assert_eq!(watcher.reading(), None);
}

#[tokio::test(start_paused = true)]
async fn a_room_the_feed_refuses_shows_nothing_and_is_asked_again_next_time() {
    struct Refusing(AtomicUsize);
    impl PresenceFeed for Refusing {
        fn watch(&self, _room_id: &str) -> Result<RoomParticipants, String> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Err("no signed-in account".to_owned())
        }
    }
    let feed = Arc::new(Refusing(AtomicUsize::new(0)));
    let mut watcher = PresenceWatcher::new(feed.clone());
    watcher.follow(Some(ROOM), Some(&run));
    watcher.follow(Some(ROOM), Some(&run));
    assert_eq!(watcher.reading(), None);
    assert_eq!(feed.0.load(Ordering::SeqCst), 2);
}

#[tokio::test(start_paused = true)]
async fn what_a_call_is_about_is_read_and_followed_without_joining_it() {
    let feed = ScriptedState::default();
    let about = |text, at| CallTopic::new(text, at);
    let raid = about("Raid night", now_ms());
    let old = about("Homework", 1);
    feed.set(
        ROOM,
        vec![
            member_about("@amy:example.test", "A1", Some(&raid)),
            member_about("@bob:example.test", "B1", Some(&old)),
        ],
    );
    let mut watcher = watcher(&feed);
    follow(&mut watcher, Some(ROOM)).await;
    let topic = |watcher: &PresenceWatcher| watcher.reading().and_then(|reading| reading.topic);
    assert_eq!(topic(&watcher).as_deref(), Some("Raid night"));

    // The same people, and one of them took the topic away.
    let taken = about("", now_ms().saturating_add(1));
    feed.set(ROOM, vec![member_about("@amy:example.test", "A1", Some(&taken))]);
    settle().await;
    assert_eq!(watcher.reading(), Some(reading(ROOM, 1)));
}

mod through_the_call_service {
    //! The call service watches the open room's call and publishes the count on `CallVm`.

    use photon_api::RoomId;
    use photon_api::calls::CallPresenceVm;
    use photon_core::CallShared;
    use photon_core::call::owner::fake::FakeCallBuilder;

    use super::*;

    fn wired(feed: &ScriptedState) -> Arc<CallShared> {
        let shared = Arc::new(CallShared::new());
        shared.wire(
            Arc::new(FakeCallBuilder),
            Arc::new(|task| {
                tokio::spawn(task);
            }),
        );
        shared.watch_presence(Arc::new(feed.clone()));
        shared
    }

    fn presence(shared: &CallShared) -> Option<CallPresenceVm> {
        shared.vm().snapshot().presence.clone()
    }

    fn counted(room: &str, people: usize) -> CallPresenceVm {
        CallPresenceVm {
            room: RoomId::new(room),
            people,
            topic: None,
        }
    }

    #[test]
    fn the_service_says_whether_it_has_a_presence_feed() {
        let shared = Arc::new(CallShared::new());
        assert!(!shared.watches_presence());
        shared.watch_presence(Arc::new(ScriptedState::default()));
        assert!(shared.watches_presence());
    }

    #[tokio::test(start_paused = true)]
    async fn the_open_rooms_count_is_on_the_call_view_model() {
        let feed = ScriptedState::default();
        feed.set(
            ROOM,
            vec![member("@amy:example.test", "A1"), member("@bob:example.test", "B1")],
        );
        let shared = wired(&feed);

        shared.follow_room(Some(&RoomId::new(ROOM)));
        settle().await;
        assert_eq!(presence(&shared), Some(counted(ROOM, 2)));
        assert_eq!(shared.vm().snapshot().people_in(ROOM), 2);

        feed.set(ROOM, vec![member("@amy:example.test", "A1")]);
        settle().await;
        assert_eq!(presence(&shared), Some(counted(ROOM, 1)), "a leave shows once synced");
    }

    #[tokio::test(start_paused = true)]
    async fn switching_rooms_never_shows_the_old_rooms_count() {
        let feed = ScriptedState::default();
        feed.set(ROOM, vec![member("@amy:example.test", "A1")]);
        let shared = wired(&feed);
        shared.follow_room(Some(&RoomId::new(ROOM)));
        settle().await;

        shared.follow_room(Some(&RoomId::new(OTHER)));
        assert_eq!(presence(&shared), None, "dropped at once, before the new read");
        settle().await;
        assert_eq!(presence(&shared), Some(counted(OTHER, 0)));

        shared.follow_room(None);
        settle().await;
        assert_eq!(presence(&shared), None);
    }

    #[tokio::test(start_paused = true)]
    async fn a_room_that_did_not_open_stops_its_watch_unless_another_opened_since() {
        let feed = ScriptedState::default();
        feed.set(ROOM, vec![member("@amy:example.test", "A1")]);
        feed.set(OTHER, vec![member("@bob:example.test", "B1")]);
        let shared = wired(&feed);

        shared.follow_room(Some(&RoomId::new(OTHER)));
        settle().await;
        shared.forget_room(&RoomId::new(ROOM));
        assert_eq!(presence(&shared), Some(counted(OTHER, 1)), "another room is open");

        shared.forget_room(&RoomId::new(OTHER));
        settle().await;
        assert_eq!(presence(&shared), None);
    }

    #[tokio::test(start_paused = true)]
    async fn a_room_opened_before_the_wiring_is_watched_once_it_comes() {
        let feed = ScriptedState::default();
        feed.set(ROOM, vec![member("@amy:example.test", "A1")]);
        let shared = Arc::new(CallShared::new());
        shared.watch_presence(Arc::new(feed.clone()));
        shared.follow_room(Some(&RoomId::new(ROOM)));
        settle().await;
        assert_eq!(presence(&shared), None, "nothing runs the watch yet");

        shared.wire(
            Arc::new(FakeCallBuilder),
            Arc::new(|task| {
                tokio::spawn(task);
            }),
        );
        settle().await;
        assert_eq!(presence(&shared), Some(counted(ROOM, 1)));
    }
}
