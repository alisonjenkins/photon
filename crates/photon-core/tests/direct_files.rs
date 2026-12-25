//! Handing a file straight to somebody: two cores, with what they tell each other carried by
//! hand and a connection in memory.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::time::Duration;

use photon_api::RoomId;
use photon_api::contract::events::Recorder;
use photon_api::direct_files::DirectFileFailed;
use photon_api::direct_files::DirectFileState;
use photon_api::direct_files::DirectFileVm;
use photon_api::direct_files::DirectFilesApi;
use photon_api::events::Event;
use photon_api::events::EventsApi;
use photon_api::rooms::RoomsApi;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_api::settings::Edit;
use photon_api::settings::SettingsApi;
use photon_api::timeline::NotificationKind;
use photon_client::DirectPeer;
use photon_client::HeardDirectWord;
use photon_client::RoomKind;
use photon_client::RoomSummary;
use photon_core::FakeCore;
use photon_matrixrtc::direct_word::DirectStep;
use photon_platform::BoxFuture;
use photon_platform::direct_link::Answered;
use photon_platform::direct_link::DirectLink;
use photon_platform::direct_link::DirectLinks;
use photon_platform::direct_link::NoLink;
use photon_platform::direct_link::Piece;
use photon_platform::direct_link::TakeAnswer;
use support::fake_client;
use support::room_summary;
use support::signed_in_core;
use tempfile::TempDir;
use tokio::sync::Mutex as Turn;
use tokio::sync::mpsc;

const CHAT: &str = "!chat:example.org";

struct Pipe {
    out: mpsc::UnboundedSender<Piece>,
    incoming: Turn<mpsc::UnboundedReceiver<Piece>>,
    /// The connection is lost after this many more pieces.
    left: AtomicUsize,
}

impl DirectLink for Pipe {
    fn send(&self, piece: Piece) -> BoxFuture<'_, Result<(), NoLink>> {
        Box::pin(async move { self.out.send(piece).map_err(|_| NoLink) })
    }

    fn next(&self) -> BoxFuture<'_, Option<Piece>> {
        Box::pin(async move {
            let left = self.left.load(Ordering::Relaxed).checked_sub(1)?;
            self.left.store(left, Ordering::Relaxed);
            self.incoming.lock().await.recv().await
        })
    }
}

/// Connections in memory. The words are the number of one.
#[derive(Clone)]
struct Halls {
    waiting: Arc<Mutex<HashMap<String, Pipe>>>,
    lasts: usize,
}

impl Halls {
    fn waiting(&self) -> std::sync::MutexGuard<'_, HashMap<String, Pipe>> {
        self.waiting.lock().expect("no test holds it and fails")
    }
}

impl DirectLinks for Halls {
    fn offer(&self, _: Vec<String>) -> BoxFuture<'_, Result<(String, TakeAnswer), NoLink>> {
        let halls = self.clone();
        let take: TakeAnswer = Box::new(move |answer| {
            let pipe: Arc<dyn DirectLink> = Arc::new(halls.waiting().remove(&answer).ok_or(NoLink)?);
            Ok(pipe)
        });
        Box::pin(std::future::ready(Ok(("hall".to_owned(), take))))
    }

    fn answer(
        &self,
        offer: String,
        _: Vec<String>,
    ) -> BoxFuture<'_, Result<Answered, NoLink>> {
        let (to_amy, from_bob) = mpsc::unbounded_channel();
        let (to_bob, from_amy) = mpsc::unbounded_channel();
        let pipe = |out, incoming| Pipe {
            out,
            incoming: Turn::new(incoming),
            left: AtomicUsize::new(self.lasts),
        };
        self.waiting().insert(offer.clone(), pipe(to_amy, from_amy));
        let link: Arc<dyn DirectLink> = Arc::new(pipe(to_bob, from_bob));
        Box::pin(std::future::ready(Ok((offer, link))))
    }
}

struct Side {
    name: &'static str,
    core: Arc<FakeCore>,
    session: Session<SignedIn>,
    recorder: Arc<Recorder>,
    folder: TempDir,
}

impl Side {
    fn new(name: &'static str, other: &str, halls: &Halls) -> Self {
        let chat = RoomSummary {
            display_name: other.to_owned(),
            kind: RoomKind::Direct,
            ..room_summary(CHAT)
        };
        let client = fake_client().with_room(chat, Vec::new());
        let (core, session) = signed_in_core(&client);
        support::block_on(core.start_room_list(&session)).expect("the room list starts");
        core.poll_room_list(&session);
        let recorder = Arc::new(Recorder::default());
        core.attach_events(recorder.clone());
        core.port().chat_with(DirectPeer {
            user_id: format!("@{other}:example.org"),
            devices: vec![other.to_uppercase(), "OLD".to_owned()],
        });
        core.use_direct_links(Arc::new(halls.clone()));
        let folder = tempfile::tempdir().expect("a folder");
        core.use_downloads(Some(folder.path().to_owned()), Arc::new(|_| Ok(())));
        Self {
            name,
            core: Arc::new(core),
            session,
            recorder,
            folder,
        }
    }

    fn files(&self) -> Arc<[DirectFileVm]> {
        Arc::clone(&self.core.direct_files().snapshot())
    }

    fn state(&self) -> Option<DirectFileState> {
        self.files().first().map(|file| file.state.clone())
    }

    fn downloads(&self) -> Vec<String> {
        let files = std::fs::read_dir(self.folder.path()).expect("the folder reads");
        files
            .filter_map(|file| file.ok()?.file_name().into_string().ok())
            .collect()
    }
}

struct World {
    amy: Side,
    bob: Side,
    runtime: tokio::runtime::Runtime,
}

impl World {
    fn new(lasts: usize) -> Self {
        let halls = Halls {
            waiting: Arc::default(),
            lasts,
        };
        Self {
            amy: Side::new("amy", "bob", &halls),
            bob: Side::new("bob", "amy", &halls),
            runtime: tokio::runtime::Runtime::new().expect("a runtime"),
        }
    }

    /// Carries what each told to the other.
    fn carry(&self) {
        for (from, to) in [(&self.amy, &self.bob), (&self.bob, &self.amy)] {
            for (devices, word) in from.core.port().take_direct_words() {
                if !devices.contains(&to.name.to_uppercase()) {
                    continue;
                }
                to.core.port().deliver_direct_word(HeardDirectWord {
                    user_id: format!("@{}:example.org", from.name),
                    device_id: from.name.to_uppercase(),
                    name: from.name.to_owned(),
                    word,
                });
            }
            to.core.poll_room_list(&to.session);
        }
    }

    fn until(&self, what: &str, done: impl Fn(&Self) -> bool) {
        for _ in 0..500 {
            self.carry();
            if done(self) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("{what}: {:?} {:?}", self.amy.files(), self.bob.files());
    }

    /// Amy offers a file of `bytes` bytes, and Bob hears of it.
    fn offered(&self, bytes: usize) -> (PathBuf, Vec<u8>) {
        self.offered_with((0..=250_u8).cycle().take(bytes).collect())
    }

    /// As [`Self::offered`], for a file of `content`.
    fn offered_with(&self, content: Vec<u8>) -> (PathBuf, Vec<u8>) {
        let path = self.sent(&content);
        self.until("Bob hears of it", |world| world.bob.state().is_some());
        (path, content)
    }

    /// Amy sends a file of `content`.
    fn sent(&self, content: &[u8]) -> PathBuf {
        let path = self.amy.folder.path().join("game.zip");
        std::fs::write(&path, content).expect("a file to send");
        self.runtime.spawn(self.amy.core.send_direct(
            &self.amy.session,
            &RoomId::new(CHAT),
            path.clone(),
            "game.zip".to_owned(),
            u64::try_from(content.len()).expect("it fits"),
        ));
        path
    }

    fn bob_accepts(&self) {
        let id = self.bob.files().first().expect("an offer").id.clone();
        self.runtime
            .spawn(self.bob.core.accept_direct(&self.bob.session, &id));
    }

    fn end(&self, side: &Side) {
        let id = side.files().first().expect("a file").id.clone();
        self.runtime.block_on(side.core.end_direct(&id));
    }
}

#[test]
fn a_file_goes_from_one_to_the_other() {
    let world = World::new(usize::MAX);
    assert!(world.amy.core.may_send_direct(&RoomId::new(CHAT)));
    assert!(!world.amy.core.may_send_direct(&RoomId::new("!x:example.org")));
    let (_, content) = world.offered(20_000_001);
    assert_eq!(world.bob.state(), Some(DirectFileState::Offered));
    assert_eq!(world.amy.state(), Some(DirectFileState::Waiting));
    let told = world.bob.recorder.events().into_iter().any(
        |event| matches!(event, Event::Notify(notice) if notice.kind == NotificationKind::File),
    );
    assert!(told, "a notification says so");
    std::fs::write(world.bob.folder.path().join("game.zip"), "mine").expect("a file in the way");
    world.bob_accepts();
    world.until("it arrives", |world| {
        world.amy.files().iter().all(DirectFileVm::is_over)
            && world.bob.files().iter().all(DirectFileVm::is_over)
    });
    assert_eq!(world.amy.state(), Some(DirectFileState::Done(None)));
    let Some(DirectFileState::Done(Some(saved))) = world.bob.state() else {
        panic!("{:?}", world.bob.files());
    };
    assert!(std::fs::read(saved.path()).expect("it is there") == content, "whole");
    let mine = std::fs::read_to_string(world.bob.folder.path().join("game.zip"));
    assert_eq!(mine.expect("it is still there"), "mine");
    assert_eq!(world.bob.downloads().len(), 2, "no part is left");
    world.end(&world.bob);
    assert!(world.bob.files().is_empty());
}

/// A video of three parts, the last of which says where it was made.
fn video_with_place() -> Vec<u8> {
    let part = |kind: &[u8; 4], body: &[u8]| {
        let len = u32::try_from(body.len().saturating_add(8)).expect("a short part");
        [&len.to_be_bytes()[..], kind, body].concat()
    };
    let place = part(b"udta", b"+48.8584+002.2945/");
    [
        part(b"ftyp", b"mp42\0\0\0\0"),
        part(b"mdat", &vec![7; 3_000_000]),
        part(b"moov", &place),
    ]
    .concat()
}

/// What Bob got of a file of `content`.
fn arrived(world: &World, content: Vec<u8>) -> Vec<u8> {
    world.offered_with(content);
    world.bob_accepts();
    world.until("it arrives", |world| world.bob.files().iter().all(DirectFileVm::is_over));
    let Some(DirectFileState::Done(Some(saved))) = world.bob.state() else {
        panic!("{:?}", world.bob.files());
    };
    std::fs::read(saved.path()).expect("it is there")
}

#[test]
fn a_video_goes_without_its_place_unless_told_otherwise() {
    let video = video_with_place();
    let tells = |file: &[u8]| file.windows(8).any(|at| at == b"+48.8584");
    let got = arrived(&World::new(usize::MAX), video.clone());
    assert_eq!(got.len(), video.len());
    assert!(got.get(..3_000_000) == video.get(..3_000_000), "its pictures are whole");
    assert!(!tells(&got));

    let world = World::new(usize::MAX);
    world
        .amy
        .core
        .edit_setting("privacy", "strip_photo_details", Edit::Toggle(false))
        .expect("the page takes it");
    assert!(arrived(&world, video.clone()) == video, "as it was");
}

#[test]
fn a_video_whose_place_cannot_be_found_is_not_offered() {
    let world = World::new(usize::MAX);
    let mut video = video_with_place();
    video.pop();
    world.sent(&video);
    let failed = DirectFileState::Failed(DirectFileFailed::DetailsNotRemoved);
    world.until("Amy is told", |world| world.amy.state().as_ref() == Some(&failed));
    assert!(world.bob.files().is_empty());
}

#[test]
fn it_can_be_refused_and_taken_back() {
    let world = World::new(usize::MAX);
    world.offered(100);
    world.end(&world.bob);
    assert!(world.bob.files().is_empty());
    let refused = DirectFileState::Failed(DirectFileFailed::Refused);
    world.until("Amy hears of it", |world| world.amy.state().as_ref() == Some(&refused));
    world.end(&world.amy);

    world.offered(100);
    world.end(&world.amy);
    world.until("Bob's offer is gone", |world| world.bob.files().is_empty());
    assert!(world.bob.downloads().is_empty());
}

#[test]
fn a_lost_connection_ends_it_for_both_and_leaves_nothing() {
    let world = World::new(40);
    world.offered(20_000_000);
    world.bob_accepts();
    world.until("both hear of it", |world| {
        world.amy.files().iter().all(DirectFileVm::is_over)
            && world.bob.files().iter().all(DirectFileVm::is_over)
    });
    assert!(matches!(world.amy.state(), Some(DirectFileState::Failed(_))));
    assert!(matches!(world.bob.state(), Some(DirectFileState::Failed(_))));
    assert!(world.bob.downloads().is_empty(), "{:?}", world.bob.downloads());
}

#[test]
fn a_file_that_changed_is_not_sent() {
    let world = World::new(usize::MAX);
    let (path, _) = world.offered(3_000_000);
    std::fs::write(path, "short").expect("it changes");
    world.bob_accepts();
    let failed = DirectFileState::Failed(DirectFileFailed::NotRead);
    world.until("Amy is told", |world| world.amy.state().as_ref() == Some(&failed));
    world.until("Bob too", |world| world.bob.files().iter().all(DirectFileVm::is_over));
    assert!(world.bob.downloads().is_empty());
}

#[test]
fn only_the_one_who_offered_speaks_for_a_file_and_not_too_often() {
    let world = World::new(usize::MAX);
    world.offered(100);
    let says = |id: &str, step| HeardDirectWord {
        user_id: "@amy:example.org".to_owned(),
        device_id: "OTHER".to_owned(),
        name: "amy".to_owned(),
        word: photon_matrixrtc::direct_word::DirectWord {
            id: id.to_owned(),
            room_id: CHAT.to_owned(),
            step,
        },
    };
    let bob = &world.bob;
    let id = bob.files().first().expect("an offer").id.clone();
    let port = bob.core.port();
    port.deliver_direct_word(says(id.as_str(), DirectStep::End));
    bob.core.poll_room_list(&bob.session);
    assert_eq!(bob.files().len(), 1, "another device does not take it back");
    for number in 0..20 {
        let name = "../../x.txt".to_owned();
        let step = DirectStep::Offer { name, bytes: 1 };
        port.deliver_direct_word(says(&number.to_string(), step));
    }
    bob.core.poll_room_list(&bob.session);
    assert_eq!(bob.files().len(), 5);
    assert!(bob.files().iter().all(|file| !file.file.contains('/')));
}
