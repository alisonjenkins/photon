//! A wake for nothing but a video's new picture shows the picture and leaves the rest of the
//! window alone; anything else waiting is still taken in. Its own test binary with one test,
//! because what a wake says is waiting is process-wide.
#![allow(clippy::expect_used)]

mod support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::Event;
use iced_test::simulator;
use photon_api::Frontend;
use photon_api::encryption::EncryptionApi;
use photon_client::{BackupStatus, EncryptionStatus, OlderHistory, RecoveryStatus};
use photon_core::call::owner::fake::FakeCallHarness;
use photon_core::call::tiles::TileTrack;
use photon_core::{Core, FakePort};
use photon_iced::shell::{Message, Shell};
use photon_iced::visibility::HIDDEN_AFTER;
use photon_platform::call_media::TrackKind;
use photon_platform::ui_wake::{self, Waiting};
use photon_types::{VideoFrame, VideoPicture};

const ROOM: &str = "!general:example.org";
/// Long enough for the fake call to connect on a busy machine; it takes milliseconds.
const CONNECT_WAIT: Duration = Duration::from_secs(10);
/// The call is up once nothing but pictures has been waiting for this long.
const QUIET: Duration = Duration::from_millis(200);

fn picture(width: u32) -> VideoPicture {
    let row = usize::try_from(width).expect("a small width");
    VideoPicture::Rgba(VideoFrame {
        width,
        height: 1,
        data: [0; 4].repeat(row),
        timestamp_us: 0,
    })
}

const fn status() -> EncryptionStatus {
    EncryptionStatus {
        recovery: RecoveryStatus::Unknown,
        backup: BackupStatus::Disabled,
        older_history: OlderHistory::Unknown,
    }
}

/// Wait until the call has published all it has to say about connecting.
fn wait_for_quiet() {
    let start = Instant::now();
    let mut quiet_since = start;
    while quiet_since.elapsed() < QUIET {
        assert!(start.elapsed() < CONNECT_WAIT, "the call never went quiet");
        if ui_wake::frame_started() == Waiting::Anything {
            quiet_since = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_new_picture_is_shown_without_looking_for_other_changes() {
    let client = support::client();
    let (core, signed_out) = Core::new(FakePort::new(client.clone()));
    let calls_runtime = tokio::runtime::Runtime::new().expect("a tokio runtime");
    let handle = calls_runtime.handle().clone();
    core.calls().wire(
        Arc::new(FakeCallHarness::with_default_peer()),
        Arc::new(move |task| {
            handle.spawn(task);
        }),
    );
    let core = Arc::new(core);
    let mut shell = Shell::new(Arc::clone(&core), signed_out);
    support::sign_in(&mut shell);
    core.calls().start(ROOM).expect("the call starts");
    let start = Instant::now();
    let camera: TileTrack = loop {
        let mut tiles = core.calls().detail().1.tiles.into_iter();
        if let Some(camera) =
            tiles.find(|tile| tile.participant.is_some() && tile.kind == TrackKind::Camera)
        {
            break camera;
        }
        assert!(start.elapsed() < CONNECT_WAIT, "no remote camera tile");
        std::thread::sleep(Duration::from_millis(10));
    };
    wait_for_quiet();
    let _ = shell.update(Message::CoreChanged);
    let width = |shell: &mut Shell<_>| {
        shell
            .gui()
            .call()
            .video()
            .picture(&camera.target)
            .map(|kept| kept.width)
    };

    // The first picture puts a tile on the stage, so everything is looked at again.
    client.change_encryption_status(status());
    let before = core.encryption().version();
    camera.slot.put(picture(2));
    let _ = shell.update(Message::Woken);
    assert_eq!(width(&mut shell), Some(2));
    let settled = core.encryption().version();
    assert!(settled > before, "the first picture changes the window");

    // The change above asked for a frame of its own; take it in.
    let _ = shell.update(Message::Woken);

    // The next only replaces the last one: the client's queue is not looked at.
    client.change_encryption_status(status());
    camera.slot.put(picture(3));
    let _ = shell.update(Message::Woken);
    assert_eq!(width(&mut shell), Some(3));
    assert_eq!(core.encryption().version(), settled, "a picture polled the client");

    // A change waiting behind a picture is taken in with it.
    camera.slot.put(picture(4));
    ui_wake::request();
    let _ = shell.update(Message::Woken);
    assert_eq!(width(&mut shell), Some(4));
    assert!(core.encryption().version() > settled, "the change was lost");

    // An open window is told without a message, which would have it built again.
    let waken = |shell: &mut Shell<_>| {
        let mut window = simulator(shell.view_of(iced::window::Id::unique()));
        let _ = window.simulate([Event::Waken]);
        let messages: Vec<Message> = window.into_messages().collect();
        for message in &messages {
            let _ = shell.update(message.clone());
        }
        messages.len()
    };
    let generation = |shell: &mut Shell<_>| {
        let call = shell.gui().call();
        let kept = call.video().picture(&camera.target);
        kept.map(|kept| kept.newest().generation)
    };
    wait_for_quiet();
    let last = generation(&mut shell);
    camera.slot.put(picture(4));
    assert_eq!(waken(&mut shell), 0, "a picture had the window built again");
    assert!(generation(&mut shell) > last, "the picture is not in its tile");

    // A picture of another size moves what is around it, so the window is built again.
    wait_for_quiet();
    camera.slot.put(picture(6));
    assert_eq!(waken(&mut shell), 1);
    assert_eq!(width(&mut shell), Some(6));

    // So is it for a change that waits with a picture.
    wait_for_quiet();
    camera.slot.put(picture(6));
    ui_wake::request();
    assert_eq!(waken(&mut shell), 1);

    // A closed window asks again for what it may have been told and not shown.
    assert_eq!(ui_wake::frame_started(), Waiting::Anything);
    let _ = shell.update(Message::CoreChanged);

    // Nothing here draws the pictures, as in a hidden window. Pictures alone find that out,
    // and the camera rests.
    let settled = core.encryption().version();
    client.change_encryption_status(status());
    std::thread::sleep(HIDDEN_AFTER);
    wait_for_quiet();
    assert!(camera.slot.is_watched(), "hidden before its time");
    camera.slot.put(picture(5));
    let _ = shell.update(Message::Woken);
    assert_eq!(core.encryption().version(), settled, "not a pictures-only wake");
    assert!(!camera.slot.is_watched(), "the unseen camera still comes");
}
