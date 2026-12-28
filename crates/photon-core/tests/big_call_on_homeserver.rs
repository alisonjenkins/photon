//! A call of many people on a real homeserver: how long it takes until everybody can hear
//! everybody who talks, what one of them leaving costs, and how soon somebody who was muted is
//! heard.
//!
//! Each person is a whole signed-in client that joins the call as the app does. Only the media
//! server and the devices are fakes, so this measures the homeserver and the keys, and nothing
//! of sound or picture. All clients share this computer with the homeserver, which makes the
//! times longer than they are for people on computers of their own.
//!
//! It needs the homeserver of `test-env`, so it is ignored by default: run
//! `just test-big-call 50`.
#![cfg(all(feature = "fake", not(target_arch = "wasm32")))]
#![allow(clippy::expect_used, clippy::panic, clippy::print_stdout)]

mod homeserver;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;

use futures_channel::mpsc::UnboundedSender;
use futures_channel::mpsc::unbounded;
use futures_util::StreamExt as _;
use futures_util::stream;
use homeserver::Person;
use photon_api::RoomId;
use photon_api::rooms::RoomPrivacy;
use photon_core::CallShared;
use photon_core::call::controls::CallControlRequest;
use photon_core::call::controls::CallControls;
use photon_core::call::delayed_leave::HeldLeave;
use photon_core::call::keys::KeyExchange;
use photon_core::call::owner::CallParts;
use photon_core::call::owner::fake::FakeGrants;
use photon_core::call::owner::fake::NoShare;
use photon_core::call::owner::run_call;
use photon_core::call::participants::SyncParticipants;
use photon_core::call::session::CallSession;
use photon_core::call::session::CallSessionConfig;
use photon_core::call::session::HttpMembership;
use photon_core::call::session::SentJoin;
use photon_core::client_port::CallsPort as _;
use photon_matrixrtc::http::HttpPort;
use photon_matrixrtc::http::HttpRequest;
use photon_matrixrtc::http::Method;
use photon_matrixrtc::keys::CallKeyRing;
use photon_matrixrtc::keys::DEFAULT_KEY_SWITCH_DELAY_MS;
use photon_matrixrtc::keys::KeySource;
use photon_matrixrtc::keys::OsKeySource;
use photon_matrixrtc::keys::Recipient;
use photon_matrixrtc::sfu_grant::GrantRequest;
use photon_matrixrtc::to_device::ToDeviceBatch;
use photon_matrixrtc::to_device::ToDeviceError;
use photon_matrixrtc::to_device::ToDeviceMessage;
use photon_matrixrtc::to_device::ToDevicePort;
use photon_platform::BoxFuture;
use photon_platform::call_media::CallMediaBackend;
use photon_platform::call_media::CallMediaCaps;
use photon_platform::call_media::ConnectError;
use photon_platform::call_media::FrameKey;
use photon_platform::call_media::MediaSession;
use photon_platform::call_media::ParticipantId;
use photon_platform::call_media::SessionError;
use photon_platform::call_media::SfuGrant;
use photon_platform::call_media::TrackId;
use photon_platform::call_media::TrackKind;
use photon_platform::call_media::TransportStats;
use photon_platform::call_media::WordsHeard;
use photon_platform::fake::FakeAudioDevices;
use photon_platform::fake::FakeCallMedia;
use photon_platform::fake::FakeCamera;
use serde_json::Value;
use serde_json::json;

/// How many are in the call unless `PHOTON_TEST_CALL_SIZE` says otherwise.
const SIZE: usize = 50;
/// How many of them have their microphone on unless `PHOTON_TEST_CALL_SENDERS` says otherwise.
const SENDERS: usize = 10;
/// How long they talk before somebody leaves.
const ACQUAINTED: Duration = Duration::from_secs(8);
/// How many are more than a membership unless `PHOTON_TEST_CALL_LIVE` says otherwise: the apps of
/// the others stop once they are in the call, and leave this computer to the homeserver and to
/// those who are measured.
const LIVE: usize = usize::MAX;
/// How many sign in, or accept their invite, at a time.
const AT_ONCE: usize = 8;
/// How long the keys may take to reach everybody.
const PATIENCE: Duration = Duration::from_mins(15);

/// How long everybody sits in the room before the call.
const SETTLE: Duration = Duration::from_secs(20);

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The newest key the media of one person has of each of the others.
type Keys = Arc<Mutex<BTreeMap<String, u8>>>;

struct Media {
    inner: FakeCallMedia,
    keys: Keys,
    sent: Arc<Sent>,
}

impl CallMediaBackend for Media {
    fn capabilities(&self) -> CallMediaCaps {
        self.inner.capabilities()
    }

    fn connect(&self, sfu: SfuGrant) -> BoxFuture<'_, Result<Box<dyn MediaSession>, ConnectError>> {
        let connecting = self.inner.connect(sfu);
        let keys = Arc::clone(&self.keys);
        let sent = Arc::clone(&self.sent);
        Box::pin(async move {
            let inner = connecting.await?;
            let session: Box<dyn MediaSession> = Box::new(Keyed { inner, keys, sent });
            Ok(session)
        })
    }
}

struct Keyed {
    inner: Box<dyn MediaSession>,
    keys: Keys,
    sent: Arc<Sent>,
}

impl MediaSession for Keyed {
    fn publish(&self, track: TrackKind) -> BoxFuture<'_, Result<TrackId, SessionError>> {
        self.inner.publish(track)
    }

    fn unpublish(&self, track_id: TrackId) -> BoxFuture<'_, Result<(), SessionError>> {
        self.inner.unpublish(track_id)
    }

    fn subscribe(
        &self,
        participant: ParticipantId,
        track: TrackKind,
    ) -> BoxFuture<'_, Result<TrackId, SessionError>> {
        self.inner.subscribe(participant, track)
    }

    fn set_frame_key(
        &self,
        participant: ParticipantId,
        index: u8,
        key: FrameKey,
    ) -> Result<(), SessionError> {
        // Two keys sent side by side come in any order.
        lock(&self.keys)
            .entry(participant.user_id.clone())
            .and_modify(|newest| *newest = index.max(*newest))
            .or_insert(index);
        self.inner.set_frame_key(participant, index, key)
    }

    fn forget_frame_keys(&self, participant: &ParticipantId) {
        lock(&self.keys).remove(&participant.user_id);
        self.inner.forget_frame_keys(participant);
    }

    fn stats(&self) -> TransportStats {
        self.inner.stats()
    }

    fn camera_senders(&self) -> Option<Vec<ParticipantId>> {
        self.inner.camera_senders()
    }

    fn send_words(&self, words: &[u8]) -> bool {
        for hears in &*lock(&self.sent.hear_words) {
            hears(words.to_vec());
        }
        true
    }

    fn hear_words(&self, heard: WordsHeard) {
        lock(&self.sent.hear_words).push(heard);
    }

    fn microphone_senders(&self) -> Option<Vec<ParticipantId>> {
        Some(lock(&self.sent.talkers).clone())
    }
}

/// What everybody sent so far.
#[derive(Default)]
struct Sent {
    requests: AtomicUsize,
    messages: AtomicUsize,
    missed: AtomicUsize,
    /// When each request began and ended.
    times: Mutex<Vec<(Instant, Instant)>>,
    /// Whose microphone is on, as a media server would say.
    talkers: Mutex<Vec<ParticipantId>>,
    /// Everybody on the media server.
    hear_words: Mutex<Vec<WordsHeard>>,
}

impl Sent {
    /// When the requests since the last call began and ended, counted from `start`.
    fn when(&self, start: Instant) -> String {
        let times = std::mem::take(&mut *lock(&self.times));
        let after = |time: Option<Instant>| {
            time.map_or(0.0, |time| time.saturating_duration_since(start).as_secs_f32())
        };
        format!(
            "  the first request began after {:.1} s, the last after {:.1} s and ended after {:.1} s",
            after(times.iter().map(|(began, _)| *began).min()),
            after(times.iter().map(|(began, _)| *began).max()),
            after(times.iter().map(|(_, ended)| *ended).max()),
        )
    }

    fn take(&self) -> (usize, usize, usize) {
        (
            self.requests.swap(0, Ordering::Relaxed),
            self.messages.swap(0, Ordering::Relaxed),
            self.missed.swap(0, Ordering::Relaxed),
        )
    }
}

struct Counted<P> {
    port: P,
    sent: Arc<Sent>,
}

impl<P: ToDevicePort> ToDevicePort for Counted<P> {
    async fn send(&self, message: ToDeviceMessage) -> Result<(), ToDeviceError> {
        self.sent.requests.fetch_add(1, Ordering::Relaxed);
        self.port.send(message).await
    }

    async fn send_batch(&self, batch: ToDeviceBatch) -> Result<Vec<Recipient>, ToDeviceError> {
        let everyone = batch.recipients.len();
        self.sent.requests.fetch_add(1, Ordering::Relaxed);
        self.sent.messages.fetch_add(everyone, Ordering::Relaxed);
        let began = Instant::now();
        let outcome = self.port.send_batch(batch).await;
        lock(&self.sent.times).push((began, Instant::now()));
        let missed = outcome.as_ref().map_or(everyone, Vec::len);
        self.sent.missed.fetch_add(missed, Ordering::Relaxed);
        outcome
    }
}

/// Somebody in the call.
struct Caller {
    person: Person,
    room: RoomId,
    own: ParticipantId,
    keys: Keys,
    controls: UnboundedSender<CallControlRequest>,
    call: tokio::task::JoinHandle<()>,
}

impl Caller {
    /// `talks` with the microphone on.
    fn joins(person: Person, room: &RoomId, sent: &Arc<Sent>, talks: bool) -> Self {
        let account = person.core.port().call_account().expect("signed in");
        let (incoming, feed) = account.key_feed(room.as_str()).into_parts();
        let own = ParticipantId {
            user_id: account.user_id.clone(),
            device_id: account.device_id.clone(),
        };
        if talks {
            lock(&sent.talkers).push(own.clone());
        }
        let status = Arc::new(CallShared::new());
        let source: Box<dyn KeySource> = Box::new(OsKeySource);
        let keys = Keys::default();
        let parts = CallParts {
            session: CallSession::new(
                Media {
                    inner: FakeCallMedia::default(),
                    keys: Arc::clone(&keys),
                    sent: Arc::clone(sent),
                },
                FakeGrants,
                HttpMembership {
                    port: account.http.clone(),
                    homeserver: account.homeserver.clone(),
                    room_id: room.to_string(),
                    user_id: own.user_id.clone(),
                    device_id: own.device_id.clone(),
                    livekit_service_url: "https://sfu.example.test".to_owned(),
                    livekit_alias: room.to_string(),
                    intent: "audio".to_owned(),
                    expires_ms: 14_400_000,
                    sent: SentJoin::default(),
                    held: HeldLeave::default(),
                    voice: Arc::clone(status.voice()),
                    topic: Arc::clone(status.topic()),
                },
                CallSessionConfig {
                    grant_request: GrantRequest {
                        room_id: room.to_string(),
                        device_id: own.device_id.clone(),
                    },
                    publish: talks.then_some(TrackKind::Microphone).into_iter().collect(),
                    reconnect: photon_core::call::state::ReconnectPolicy::default(),
                },
            ),
            controls: CallControls::<_, _, NoShare>::new(
                FakeAudioDevices::default(),
                FakeCamera::default(),
                Arc::new(|_frame| {}),
                Arc::new(|_frame| {}),
            ),
            participants: SyncParticipants {
                source: account.member_watch(room.as_str()).with_lock(),
                own: own.clone(),
            },
            keys: KeyExchange {
                ring: CallKeyRing::new(
                    room.as_str(),
                    &own.user_id,
                    &own.device_id,
                    source,
                    DEFAULT_KEY_SWITCH_DELAY_MS,
                ),
                port: Arc::new(Counted {
                    port: account.to_device,
                    sent: Arc::clone(sent),
                }),
                incoming,
                own: own.clone(),
                clock: photon_core::runtime::call_clock(),
                hold: Some(Box::new(feed)),
            },
            keep_alive: Box::pin(std::future::pending()),
        };
        let (controls, requests) = unbounded();
        let call = tokio::spawn(run_call(parts, room.to_string(), requests, status));
        Self {
            person,
            room: room.clone(),
            own,
            keys,
            controls,
            call,
        }
    }

    /// Leaves the call, and gives back who it was.
    async fn leaves(self) -> Person {
        self.controls
            .unbounded_send(CallControlRequest::Leave)
            .expect("the call runs");
        self.call.await.expect("the call ends");
        self.person
    }

    /// Where this one stands, for a call in which not everybody hears everybody.
    async fn report(&self, others: &[String], index: u8) -> String {
        let account = self.person.core.port().call_account().expect("signed in");
        let in_call = SyncParticipants {
            source: account.member_watch(self.room.as_str()),
            own: self.own.clone(),
        };
        let members = in_call.read().await.map(|now| now.others.len());
        format!(
            "{} hears {}, has the memberships of {members:?}",
            self.own.user_id,
            self.hears(others, index)
        )
    }

    /// How many of the others this one has a key of that is no older than `index`.
    fn hears(&self, others: &[String], index: u8) -> usize {
        let keys = lock(&self.keys);
        others
            .iter()
            .filter(|other| **other != self.person.user.to_string())
            .filter(|other| keys.get(*other).is_some_and(|newest| *newest >= index))
            .count()
    }
}

fn names(callers: &[Caller]) -> Vec<String> {
    callers
        .iter()
        .map(|caller| caller.person.user.to_string())
        .collect()
}

/// What an app asks the homeserver to tell it of its rooms, as the SDK's room list does.
fn rooms_asked() -> Value {
    json!({
        "conn_id": "big-call-rooms",
        "lists": {"all_rooms": {
            "ranges": [[0, 19]],
            "timeline_limit": 1,
            "required_state": [
                ["m.room.name", ""], ["m.room.encryption", ""], ["m.room.member", "$LAZY"],
                ["m.room.member", "$ME"], ["m.room.topic", ""], ["m.room.power_levels", ""],
                ["org.matrix.msc3401.call.member", "*"], ["m.room.create", ""],
            ],
        }},
        "extensions": {"receipts": {"enabled": true}, "typing": {"enabled": true},
            "account_data": {"enabled": true}},
    })
}

/// And of its keys.
fn keys_asked() -> Value {
    json!({
        "conn_id": "big-call-keys",
        "extensions": {"to_device": {"enabled": true}, "e2ee": {"enabled": true}},
    })
}

/// Keeps asking the homeserver what is new for whom `http` is signed in, and does nothing with the answers.
async fn listens(http: impl HttpPort, homeserver: String, asked: Value) {
    #[derive(serde::Deserialize)]
    struct Answer {
        pos: String,
        #[serde(default)]
        extensions: Value,
    }
    let mut asked = asked;
    let mut pos = String::new();
    loop {
        let url = format!(
            "{}/_matrix/client/unstable/org.matrix.simplified_msc3575/sync?timeout=20000{pos}",
            homeserver.trim_end_matches('/')
        );
        let answer = http
            .send(HttpRequest {
                method: Method::Post,
                url,
                authenticated: true,
                body: Some(asked.clone()),
            })
            .await;
        let answer = answer.ok().filter(|answer| answer.status == 200);
        let Some(answer) =
            answer.and_then(|answer| serde_json::from_slice::<Answer>(&answer.body).ok())
        else {
            println!("  somebody could not listen");
            pos.clear();
            tokio::time::sleep(Duration::from_secs(1)).await;
            continue;
        };
        pos = format!("&pos={}", answer.pos.replace('/', "%2F"));
        if let Some(since) = answer.extensions.pointer("/to_device/next_batch")
            && let Some(asks) = asked.pointer_mut("/extensions/to_device")
        {
            asks["since"] = since.clone();
        }
    }
}

/// New people, as many as `numbers` has, signed in.
async fn some_people(numbers: std::ops::Range<usize>) -> Vec<Person> {
    stream::iter(numbers)
        .map(|n| async move { Person::new(&format!("big{n}x")).await })
        .buffer_unordered(AT_ONCE)
        .collect()
        .await
}

/// A number from the environment, or `usual`.
fn asked(variable: &str, usual: usize) -> usize {
    std::env::var(variable)
        .ok()
        .and_then(|number| number.parse().ok())
        .unwrap_or(usual)
}

/// How long until every one of `callers` can hear all of `names`, but for themselves, with keys
/// no older than `index`, and until half of all those pairs could.
async fn all_hear(callers: &[Caller], names: &[String], index: u8) -> (Duration, Duration) {
    let began = Instant::now();
    let pairs: usize = callers
        .iter()
        .map(|caller| {
            let own = caller.person.user.to_string();
            names.iter().filter(|name| **name != own).count()
        })
        .sum();
    let mut half = None;
    let mut said = began;
    loop {
        let heard: usize = callers
            .iter()
            .map(|caller| caller.hears(names, index))
            .sum();
        if heard.saturating_mul(2) >= pairs {
            half.get_or_insert_with(|| began.elapsed());
        }
        if heard == pairs {
            let all = began.elapsed();
            return (half.unwrap_or(all), all);
        }
        if said.elapsed() >= Duration::from_secs(10) {
            said = Instant::now();
            println!("  after {:.0?}: {heard} of {pairs}", began.elapsed());
        }
        if began.elapsed() >= PATIENCE {
            for caller in callers {
                println!("{}", caller.report(names, index).await);
            }
            panic!("only {heard} of {pairs} pairs have key {index}");
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn log_if_asked() {
    if let Ok(filter) = std::env::var("RUST_LOG") {
        tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_ansi(false)
            .with_writer(std::io::stderr)
            .init();
    }
}

/// The last of `people` makes a room, and everybody joins it.
async fn meet(people: &mut Vec<Person>, stopped: &[Person]) -> RoomId {
    let host = people.pop().expect("somebody");
    let guests: Vec<&Person> = people.iter().chain(stopped).collect();
    let room = host.make("A big call", RoomPrivacy::Private, &guests).await;
    stream::iter(people.iter().chain(stopped))
        .for_each_concurrent(AT_ONCE, |person| person.accept(&room))
        .await;
    // A room in which nothing was ever said is read to its start again and again.
    host.opens(&room).await;
    host.says("Shall we talk?").await;
    people.push(host);
    room
}

/// `stopped` join the call in `room` and their apps stop, all that runs on `stopping`. What they
/// leave behind is their memberships, and that the homeserver has to tell them of everything.
async fn join_and_stop(
    people: &[Person],
    stopped: Vec<Person>,
    room: &RoomId,
    sent: &Arc<Sent>,
    stopping: tokio::runtime::Runtime,
) {
    let away = stopped.len();
    let account = people
        .first()
        .and_then(|person| person.core.port().call_account().ok())
        .expect("signed in");
    let accounts: Vec<_> = stopped
        .iter()
        .filter_map(|person| person.core.port().call_account().ok())
        .collect();
    {
        let _on = stopping.enter();
        for person in stopped {
            // Nothing of it may run on once its runtime is gone.
            std::mem::forget(Caller::joins(person, room, sent, false));
        }
    }
    let watch = SyncParticipants {
        source: account.member_watch(room.as_str()),
        own: ParticipantId {
            user_id: account.user_id.clone(),
            device_id: account.device_id.clone(),
        },
    };
    while watch.read().await.map_or(0, |now| now.others.len()) < away {
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    stopping.shutdown_background();
    println!("{away} are in the call with their apps stopped");
    for account in accounts {
        let http = account.http.clone();
        tokio::spawn(listens(http, account.homeserver.clone(), rooms_asked()));
        tokio::spawn(listens(account.http, account.homeserver, keys_asked()));
    }
}

#[test]
#[ignore = "needs the homeserver of test-env: just test-big-call"]
fn everybody_in_a_big_call_hears_who_talks_and_again_after_somebody_left() {
    let size = asked("PHOTON_TEST_CALL_SIZE", SIZE).max(4);
    let talk = asked("PHOTON_TEST_CALL_SENDERS", SENDERS).clamp(1, size);
    log_if_asked();
    let live = asked("PHOTON_TEST_CALL_LIVE", LIVE).clamp(talk.saturating_add(2).min(size), size);
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    // Everything of those whose apps stop runs here, and ends with it.
    let stopping = tokio::runtime::Runtime::new().expect("a runtime");
    runtime.block_on(async {
        let began = Instant::now();
        let stopped = stopping
            .spawn(some_people(live..size))
            .await
            .expect("people");
        let mut people = some_people(0..live).await;
        let room = meet(&mut people, &stopped).await;
        println!(
            "{size} people are in the room after {:.0?}",
            began.elapsed()
        );
        // Whoever joins a call usually looks at its room.
        stream::iter(&people)
            .for_each_concurrent(AT_ONCE, |person| person.opens(&room))
            .await;
        // What signing in and joining the room left to do is not the call's.
        tokio::time::sleep(SETTLE).await;

        let sent = Arc::new(Sent::default());
        if stopped.is_empty() {
            stopping.shutdown_background();
        } else {
            join_and_stop(&people, stopped, &room, &sent, stopping).await;
            tokio::time::sleep(SETTLE).await;
            sent.take();
            sent.when(began);
        }
        let start = Instant::now();
        let mut callers: Vec<Caller> = people
            .into_iter()
            .enumerate()
            .map(|(n, person)| Caller::joins(person, &room, &sent, n < talk))
            .collect();
        let mut talkers = names(&callers);
        talkers.truncate(talk);
        let (half, all) = all_hear(&callers, &talkers, 0).await;
        let (requests, messages, missed) = sent.take();
        println!(
            "all join at once and {talk} talk: half of the keys after {half:.1?}, all after {all:.1?}; \
             {messages} keys in {requests} requests, {missed} missed at first"
        );
        println!("{}", sent.when(start));

        // Each tells the others its public key within seconds of the first key it is sent.
        tokio::time::sleep(ACQUAINTED).await;
        sent.take();
        let start = Instant::now();
        let away = callers.pop().expect("somebody").leaves().await;
        talkers.truncate(callers.len());
        let (half, all) = all_hear(&callers, &talkers, 1).await;
        let (requests, messages, missed) = sent.take();
        println!(
            "one leaves: half of the new keys after {half:.1?}, all after {all:.1?}; \
             {messages} keys in {requests} requests, {missed} missed at first"
        );
        println!("{}", sent.when(start));
        assert!(
            requests <= size.saturating_mul(2),
            "{requests} requests for one person who left a call of {size}"
        );

        if let Some(quiet) = callers.get(talk) {
            quiet
                .controls
                .unbounded_send(CallControlRequest::SetMuted(false))
                .expect("the call runs");
            let quiet = [quiet.person.user.to_string()];
            let (half, all) = all_hear(&callers, &quiet, 0).await;
            let (requests, messages, _) = sent.take();
            println!(
                "one unmutes: half have the key after {half:.1?}, all after {all:.1?}; \
                 {messages} keys in {requests} requests"
            );
        }

        let start = Instant::now();
        let newcomer = [Caller::joins(away, &room, &sent, false)];
        let (half, all) = all_hear(&newcomer, &talkers, 1).await;
        let (requests, messages, missed) = sent.take();
        println!(
            "one joins: hears half of who talks after {half:.1?}, all after {all:.1?}; \
             {messages} keys in {requests} requests, {missed} missed at first"
        );
        println!("{}", sent.when(start));
        callers.extend(newcomer);

        stream::iter(callers)
            .for_each_concurrent(AT_ONCE, |caller| async move {
                drop(caller.leaves().await);
            })
            .await;
    });
}
