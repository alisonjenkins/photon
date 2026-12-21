//! Remote call video reaching the call area: the shell, woken by the core, hands each
//! track's newest frame to its sink. The call runs the real call owner over fake media, so
//! no network or device is opened, and no sound is made.
#![allow(clippy::expect_used)]

use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use elementium_client::fake::FakeClient;
use elementium_platform::call_media::TrackKind;
use elementium_types::{VideoFrame, VideoPicture};
use photon_api::Frontend;
use photon_core::call::owner::fake::FakeCallHarness;
use photon_core::call::tiles::TileTrack;
use photon_core::{CallShared, Core, FakeCore, FakePort};
use photon_iced::shell::{Message, Shell};

const ROOM: &str = "!general:example.org";
/// Long enough for the fake call to connect on a busy machine; it takes milliseconds.
const CONNECT_WAIT: Duration = Duration::from_secs(10);

/// A shell whose core runs `harness`'s call owner, and that call's service.
fn shell_over(harness: &FakeCallHarness) -> (Shell<FakeCore>, Arc<CallShared>) {
    static CALLS: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    let handle = CALLS
        .get_or_init(|| tokio::runtime::Runtime::new().expect("a tokio runtime"))
        .handle()
        .clone();
    let (core, signed_out) = Core::new(FakePort::new(FakeClient::new()));
    let calls = Arc::clone(core.calls());
    calls.wire(
        Arc::new(harness.clone()),
        Arc::new(move |task| {
            handle.spawn(task);
        }),
    );
    (Shell::new(Arc::new(core), signed_out), calls)
}

fn remote_camera(calls: &CallShared) -> Option<TileTrack> {
    calls
        .detail()
        .1
        .tiles
        .into_iter()
        .find(|tile| tile.participant.is_some() && tile.kind == TrackKind::Camera)
}

fn wait_for_remote_camera(calls: &CallShared) -> TileTrack {
    let start = Instant::now();
    loop {
        if let Some(camera) = remote_camera(calls) {
            return camera;
        }
        assert!(start.elapsed() < CONNECT_WAIT, "no remote camera tile");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_remote_cameras_frame_reaches_the_call_area_when_the_core_wakes_the_shell() {
    let harness = FakeCallHarness::with_default_peer();
    let (mut shell, calls) = shell_over(&harness);
    calls.start(ROOM).expect("the call starts");
    let camera = wait_for_remote_camera(&calls);
    let _ = shell.update(Message::CoreChanged);
    assert!(shell.gui().call().video().picture(&camera.target).is_none());

    camera.slot.put(VideoPicture::Rgba(VideoFrame {
        width: 4,
        height: 2,
        data: vec![0; 32],
        timestamp_us: 0,
    }));
    let _ = shell.update(Message::CoreChanged);

    let kept = shell
        .gui()
        .call()
        .video()
        .picture(&camera.target)
        .expect("the remote camera's picture is kept");
    assert_eq!((kept.width, kept.height), (4, 2));
}
