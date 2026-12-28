//! Shared by the integration tests: running futures, a fake client with an account, and the
//! places that turn a core into a signed-in session.
#![cfg(feature = "fake")]
#![allow(dead_code, clippy::expect_used, clippy::panic)]

use std::cell::RefCell;
use std::future::Future;
use std::mem::ManuallyDrop;
use std::pin::{Pin, pin};
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

use photon_api::app_lock::AppLockApi;
use photon_api::app_lock::PinChange;
use photon_api::app_lock::PinEntry;
use photon_client::fake::FakeClient;
use photon_client::{
    Decryption, EventItem, EventRef, ItemBody, ItemContent, Membership, RoomKind, RoomSummary,
    SendState, Sender, TimelineItem, UnreadCounts,
};
use photon_api::session::{
    Password, PasswordSignIn, Session, SessionApi, SessionSlot, SignedIn, SignedOut,
};
use photon_platform::fake::FakeSecretStore;
use photon_core::{CallSpawn, Core, FakeCore, FakePort};

pub const USER: &str = "@alice:example.org";
pub const SECRET: &str = "correct horse battery staple";

pub fn block_on<T>(future: impl Future<Output = T>) -> T {
    let mut future = pin!(future);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(value) = future.as_mut().poll(&mut cx) {
            return value;
        }
        run_spawned();
        std::thread::yield_now();
    }
}

type Task = Pin<Box<dyn Future<Output = ()> + Send>>;

thread_local! {
    /// Work the core spawned from this test's thread; [`block_on`] and [`settle`] run it.
    ///
    /// What is left when the test ends is never dropped: that would enter the task's span while
    /// the thread's other locals go, and abort the run when the one tracing needs went first.
    static SPAWNED: ManuallyDrop<RefCell<Vec<Task>>> =
        const { ManuallyDrop::new(RefCell::new(Vec::new())) };
}

/// Polls every spawned task once and keeps the unfinished ones. The tasks are taken out
/// first, so a task may spawn another while it runs.
fn run_spawned() {
    let tasks = SPAWNED.with(|spawned| std::mem::take(&mut *spawned.borrow_mut()));
    let mut cx = Context::from_waker(Waker::noop());
    let mut pending: Vec<Task> = tasks
        .into_iter()
        .filter_map(|mut task| task.as_mut().poll(&mut cx).is_pending().then_some(task))
        .collect();
    SPAWNED.with(|spawned| {
        let mut spawned = spawned.borrow_mut();
        pending.append(&mut spawned);
        *spawned = pending;
    });
}

/// Runs the spawned tasks until each has handled what it was sent. The fake call task
/// never waits on a timer, so a few rounds are enough.
pub fn settle() {
    for _ in 0..64 {
        run_spawned();
    }
}

/// Spawns onto this test's thread, to be run by [`block_on`] and [`settle`].
pub fn spawn_here() -> CallSpawn {
    Arc::new(|task| SPAWNED.with(|spawned| spawned.borrow_mut().push(task)))
}

/// A core, its port, and a session signed in on it.
pub fn signed_in_call_core() -> (FakeCore, FakePort, Session<SignedIn>) {
    let port = FakePort::new(fake_client());
    let (core, entry) = Core::new(port.clone());
    core.calls()
        .wire(Arc::new(port.call_builder()), spawn_here());
    let session = signed_in(&core, entry, USER, SECRET);
    (core, port, session)
}

/// A core over `client`, signed in as [`USER`], and the session token it handed out. The one
/// place a test gets a session, so a change to how sessions are built touches one function.
pub fn signed_in_core(client: &FakeClient) -> (FakeCore, Session<SignedIn>) {
    let (core, entry) = Core::new(FakePort::new(client.clone()));
    let request = PasswordSignIn {
        homeserver: "example.org".to_owned(),
        username: USER.to_owned(),
        password: Password::new(SECRET.to_owned()),
    };
    let session = block_on(core.sign_in_password(entry, request)).expect("the account signs in");
    (core, session)
}

/// A signed-in session of `core`, from the entry token `Core::new` handed out with it. The
/// one place the tests obtain a session, so a change to how sessions are built touches this
/// function only.
pub fn signed_in(
    core: &FakeCore,
    entry: Session<SignedOut>,
    user: &str,
    password: &str,
) -> Session<SignedIn> {
    let SessionSlot::SignedOut(session) = block_on(core.restore(entry)) else {
        panic!("a fresh core restored a session");
    };
    let request = PasswordSignIn {
        homeserver: "example.org".to_owned(),
        username: user.to_owned(),
        password: Password::new(password.to_owned()),
    };
    block_on(core.sign_in_password(session, request))
        .unwrap_or_else(|failed| panic!("sign-in refused: {}", failed.failure))
}

pub fn fake_client() -> FakeClient {
    FakeClient::new().with_account(USER, SECRET)
}

pub fn fake_core(client: &FakeClient) -> FakeCore {
    Core::new(FakePort::new(client.clone())).0
}

/// The timeline tests' way to obtain a session. They sign in more than once per core, so each
/// sign-in starts from a fresh signed-out token rather than the entry token `Core::new` gave.
pub fn fresh_signed_in(core: &FakeCore) -> Session<SignedIn> {
    let request = PasswordSignIn {
        homeserver: "example.org".to_owned(),
        username: USER.to_owned(),
        password: Password::new(SECRET.to_owned()),
    };
    block_on(core.sign_in_password(Session::signed_out(), request)).expect("the account signs in")
}

pub fn room_summary(id: &str) -> RoomSummary {
    RoomSummary {
        powers: photon_client::RoomPowers::default(),
        marks: photon_client::RoomMarks::default(),
        topic: None,
        versions: photon_client::RoomVersions::default(),
        public: false,
        call: Vec::new(),
        avatar: None,
        room_id: id.to_owned(),
        display_name: id.to_owned(),
        encrypted: false,
        call_intent: photon_client::CallIntent::Unspecified,
        unread: UnreadCounts {
            messages: 0,
            notifications: 0,
            highlights: 0,
        },
        membership: Membership::Joined,
        kind: RoomKind::Room,
    }
}

/// A text message from someone else, delivered.
pub fn message_from_other(id: &str, body: &str) -> TimelineItem {
    TimelineItem {
        id: id.to_owned(),
        body: ItemBody::Event(Box::new(EventItem {
            event_ref: EventRef::Remote {
                event_id: format!("${id}"),
            },
            sender: Sender {
                avatar: None,
                user_id: "@bob:example.org".to_owned(),
                display_name: Some("Bob".to_owned()),
            },
            timestamp_ms: 1_700_000_000_000,
            content: ItemContent::Text {
                body: body.to_owned(),
            },
            decryption: Decryption::Plain,
            send_state: None::<SendState>,
            thread_root: None,
            thread_replies: 0,
            in_reply_to: None,
            reactions: Vec::new(),
            edited: false,
            highlighted: false,
            formatted: None,
            readers: Vec::new(),
            mentions: Vec::new(),
        })),
    }
}

/// A text message from the signed-in user, delivered.
pub fn own_message(id: &str, body: &str) -> TimelineItem {
    let mut item = message_from_other(id, body);
    if let ItemBody::Event(event) = &mut item.body {
        USER.clone_into(&mut event.sender.user_id);
        event.sender.display_name = None;
        event.send_state = Some(SendState::Sent);
    }
    item
}

/// A clock that moves on a second every time it is read, so the sound throttle never holds
/// back a test's sounds; [`StillClock`] is the one that does.
#[derive(Debug, Default)]
pub struct SteppingClock {
    now_ms: std::sync::atomic::AtomicU64,
}

impl photon_core::runtime::KeyClock for SteppingClock {
    fn now_ms(&self) -> u64 {
        self.now_ms
            .fetch_add(1_000, std::sync::atomic::Ordering::Relaxed)
    }

    fn sleep(&self, _ms: u64) -> photon_platform::BoxFuture<'static, ()> {
        Box::pin(async {})
    }
}

/// A clock that never moves: every sound is pushed in the same instant.
#[derive(Debug, Default)]
pub struct StillClock;

impl photon_core::runtime::KeyClock for StillClock {
    fn now_ms(&self) -> u64 {
        0
    }

    fn sleep(&self, _ms: u64) -> photon_platform::BoxFuture<'static, ()> {
        Box::pin(async {})
    }
}

/// [`fake_core`] whose sounds are never throttled.
pub fn unthrottled_core(client: &FakeClient) -> FakeCore {
    fake_core(client).with_clock(Arc::new(SteppingClock::default()))
}

/// Set a PIN on `core`, and lock it.
pub fn lock_photon(core: &FakeCore) {
    core.use_lock_store(Arc::new(FakeSecretStore::default()));
    core.ask_pin(PinChange::Set);
    let entry = PinEntry {
        current: Password::new(String::new()),
        new: Password::new("2468".to_owned()),
        repeat: Password::new("2468".to_owned()),
    };
    block_on(core.save_pin(entry).expect("the PIN is taken"));
    assert!(core.lock_app());
}
