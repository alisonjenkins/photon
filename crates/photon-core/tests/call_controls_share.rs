//! The error line the call controls hand to the UI, and what they forward to the media tap and
//! the screen share. Only the platform fakes are used: no microphone, camera or screen is opened.
#![cfg(not(target_arch = "wasm32"))]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::unwrap_used
)]

use std::future::Future;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use photon_matrixrtc::membership_send::SendError;
use photon_matrixrtc::sfu_grant::{
    GrantRequest, Jwt, SfuGrant as GrantReply, SfuGrantError, SfuGrantProvider,
};
use photon_platform::call_media::{MediaWriter, TrackKind, TransportStats};
use photon_platform::capture::{AudioFrameSink, VideoFrameSink};
use photon_platform::devices::CameraBackend;
use photon_platform::fake::{FakeAudioDevices, FakeCallMedia, FakeCamera};
use photon_platform::{AudioScope, MaybeSend};
use photon_types::MediaDevice;
use photon_api::share_cut::{ShareCut, SharePart, ShareSends};
use photon_core::call::controls::{
    CallControlRequest, CallControls, ControlsStatus, CutShare, MediaTap, ShareChange, ShareControl, ShareState, error_chain,
};
use photon_core::call::session::{CallSession, CallSessionConfig, MembershipPort};
use photon_core::call::state::ReconnectPolicy;

const NOW: Duration = Duration::ZERO;

#[derive(Debug, thiserror::Error)]
#[error("outer failure")]
struct Outer(#[source] Middle);

#[derive(Debug, thiserror::Error)]
#[error("middle failure")]
struct Middle(#[source] Inner);

#[derive(Debug, thiserror::Error)]
#[error("inner failure")]
struct Inner;

#[test]
fn an_error_with_causes_is_one_line_with_each_cause_after_it() {
    let error = Outer(Middle(Inner));

    assert_eq!(
        error_chain(&error),
        "outer failure: middle failure: inner failure"
    );
}

#[test]
fn an_error_without_a_cause_is_its_own_message() {
    assert_eq!(error_chain(&Inner), "inner failure");
}

struct Grants;

impl SfuGrantProvider for Grants {
    async fn grant(&self, _request: &GrantRequest) -> Result<GrantReply, SfuGrantError> {
        Ok(GrantReply {
            url: "wss://sfu.example.test".to_owned(),
            jwt: Jwt::new("jwt-for-tests".to_owned()),
        })
    }
}

struct Membership;

impl MembershipPort for Membership {
    async fn send_join(&self) -> Result<(), SendError> {
        Ok(())
    }

    async fn send_leave(&self) -> Result<(), SendError> {
        Ok(())
    }
}

/// Records what the controls told the media pipeline.
#[derive(Default)]
struct Tap {
    /// One entry per `bind`: whether a writer was handed over.
    binds: Mutex<Vec<bool>>,
    stats_calls: AtomicUsize,
    share_ended: AtomicUsize,
    /// How much of the share may go out, each time that changed.
    cuts: Mutex<Vec<ShareCut>>,
}

impl MediaTap for Tap {
    fn bind(&self, writer: Option<Arc<dyn MediaWriter>>) {
        self.binds.lock().unwrap().push(writer.is_some());
    }

    fn add_stats(&self, stats: &mut TransportStats) {
        self.stats_calls.fetch_add(1, Ordering::SeqCst);
        stats.call.participants = 7;
    }

    fn share_ended(&self) {
        self.share_ended.fetch_add(1, Ordering::SeqCst);
        self.cuts.lock().unwrap().push(ShareCut::default());
    }

    fn cut_share(&self, cut: ShareCut) {
        self.cuts.lock().unwrap().push(cut);
    }
}

/// What the user does with the platform's picker.
#[derive(PartialEq, Eq)]
enum Picker {
    Picks,
    Closed,
}

/// A screen share the test scripts: what each end and start check answers, and what the
/// controls asked of it.
struct Share {
    not_restored: ShareChange,
    gone: ShareChange,
    stream_ready: bool,
    follow: bool,
    picker: Picker,
    live: bool,
    stops: usize,
}

impl Default for Share {
    fn default() -> Self {
        Self {
            not_restored: ShareChange::Unchanged,
            gone: ShareChange::Unchanged,
            stream_ready: false,
            follow: false,
            picker: Picker::Picks,
            live: false,
            stops: 0,
        }
    }
}

#[derive(Debug, thiserror::Error)]
#[error("no screen share is started in these tests")]
struct ShareError;

impl ShareState for Share {
    type Error = ShareError;

    fn fill_status(&self, status: &mut ControlsStatus) {
        status.screen_live = self.live;
    }

    fn set_error(&mut self, _error: Option<String>) {}

    fn set_follow_active_tab(&mut self, _on: bool) {}

    async fn list_sounds(&mut self) {}

    async fn follow_audio(&mut self, _now: Duration) -> bool {
        self.follow
    }
}

// Plain `ready` futures: an `async fn` here would capture the session borrow, which is not `Send`.
impl<M, G, S> ShareControl<M, G, S> for Share
where
    M: photon_platform::call_media::CallMediaBackend,
    G: SfuGrantProvider,
    S: MembershipPort,
{
    fn end_if_not_restored(
        &mut self,
        _session: &mut CallSession<M, G, S>,
    ) -> impl Future<Output = ShareChange> + MaybeSend {
        std::future::ready(self.not_restored)
    }

    fn end_if_gone(
        &mut self,
        _session: &mut CallSession<M, G, S>,
    ) -> impl Future<Output = ShareChange> + MaybeSend {
        std::future::ready(self.gone)
    }

    fn start_screen(
        &mut self,
        _session: &mut CallSession<M, G, S>,
    ) -> impl Future<Output = Result<(), ShareError>> + MaybeSend {
        if self.picker == Picker::Closed {
            return std::future::ready(Err(ShareError));
        }
        self.live = true;
        std::future::ready(Ok(()))
    }

    fn start_camera<C: CameraBackend>(
        &mut self,
        _session: &mut CallSession<M, G, S>,
        _cameras: &C,
        _device: &MediaDevice,
    ) -> impl Future<Output = Result<(), ShareError>> + MaybeSend {
        std::future::ready(Ok(()))
    }

    fn start_sound(
        &mut self,
        _session: &mut CallSession<M, G, S>,
        _scope: AudioScope,
    ) -> impl Future<Output = Result<(), ShareError>> + MaybeSend {
        std::future::ready(Ok(()))
    }

    async fn start_stream(&mut self) -> Result<(), ShareError> {
        Ok(())
    }

    fn start_stream_if_ready(
        &mut self,
        _session: &mut CallSession<M, G, S>,
    ) -> impl Future<Output = bool> + MaybeSend {
        std::future::ready(self.stream_ready)
    }

    fn set_audio(
        &mut self,
        _session: &mut CallSession<M, G, S>,
        _scope: AudioScope,
    ) -> impl Future<Output = Result<(), ShareError>> + MaybeSend {
        std::future::ready(Ok(()))
    }

    fn stop(
        &mut self,
        _session: &mut CallSession<M, G, S>,
    ) -> impl Future<Output = ()> + MaybeSend {
        self.stops += 1;
        self.live = false;
        std::future::ready(())
    }

    fn leave(
        &mut self,
        _session: &mut CallSession<M, G, S>,
    ) -> impl Future<Output = ()> + MaybeSend {
        std::future::ready(())
    }
}

type Session = CallSession<FakeCallMedia, Grants, Membership>;
type Controls = CallControls<FakeAudioDevices, FakeCamera, Share>;

fn session(publish: Vec<TrackKind>) -> Session {
    CallSession::new(
        FakeCallMedia::default(),
        Grants,
        Membership,
        CallSessionConfig {
            grant_request: GrantRequest {
                room_id: "!room:example.test".to_owned(),
                device_id: "DEVICE".to_owned(),
            },
            publish,
            reconnect: ReconnectPolicy::default(),
        },
    )
}

/// The tap as the controls take it; the test keeps its own handle to read the counters.
fn as_tap(tap: &Arc<Tap>) -> Arc<dyn MediaTap> {
    let shared: Arc<Tap> = Arc::clone(tap);
    shared
}

fn controls() -> Controls {
    let audio_sink: AudioFrameSink = Arc::new(|_frame| {});
    let video_sink: VideoFrameSink = Arc::new(|_frame| {});
    Controls::new(
        FakeAudioDevices::default(),
        FakeCamera::default(),
        audio_sink,
        video_sink,
    )
}

#[tokio::test]
async fn the_media_tap_is_bound_to_the_session_writer_when_the_call_syncs() {
    let tap = Arc::new(Tap::default());
    let controls = controls().with_media_tap(as_tap(&tap));
    let mut session = session(vec![TrackKind::Camera, TrackKind::Microphone]);

    controls.sync_media(&session);
    assert_eq!(
        tap.binds.lock().unwrap().clone(),
        [false],
        "before the join there is no writer to hand over"
    );

    session.join(NOW).await.unwrap();
    controls.sync_media(&session);
    assert_eq!(
        tap.binds.lock().unwrap().clone(),
        [false, true],
        "after the join the tap gets the session's writer"
    );
}

#[test]
fn the_media_tap_adds_its_counters_to_the_stats_it_is_given() {
    let tap = Arc::new(Tap::default());
    let controls = controls().with_media_tap(as_tap(&tap));
    let mut stats = TransportStats::default();

    controls.add_media_stats(&mut stats);

    assert_eq!(tap.stats_calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        stats.call.participants, 7,
        "the tap's counters reach the caller"
    );
}

#[test]
fn stats_are_untouched_when_there_is_no_media_tap() {
    let controls = controls();
    let mut stats = TransportStats::default();

    controls.add_media_stats(&mut stats);

    assert_eq!(stats, TransportStats::default());
}

#[tokio::test]
async fn a_share_that_is_not_restored_reports_whether_anything_ended() {
    for (change, reported, tap_calls) in [
        (ShareChange::Unchanged, false, 0),
        (ShareChange::AudioEnded, true, 0),
        (ShareChange::Ended, true, 1),
    ] {
        let tap = Arc::new(Tap::default());
        let mut controls = controls().with_media_tap(as_tap(&tap));
        controls.share_mut().not_restored = change;
        let mut session = session(Vec::new());

        let ended = controls.end_share_if_not_restored(&mut session).await;

        assert_eq!(ended, reported, "{change:?}: what the caller is told");
        assert_eq!(
            tap.share_ended.load(Ordering::SeqCst),
            tap_calls,
            "{change:?}: the tap forgets the picture only when the whole share ended"
        );
    }
}

#[tokio::test]
async fn a_share_whose_source_is_gone_reports_whether_anything_ended() {
    for (change, reported, tap_calls) in [
        (ShareChange::Unchanged, false, 0),
        (ShareChange::AudioEnded, true, 0),
        (ShareChange::Ended, true, 1),
    ] {
        let tap = Arc::new(Tap::default());
        let mut controls = controls().with_media_tap(as_tap(&tap));
        controls.share_mut().gone = change;
        let mut session = session(Vec::new());

        let ended = controls.end_share_if_gone(&mut session).await;

        assert_eq!(ended, reported, "{change:?}: what the caller is told");
        assert_eq!(
            tap.share_ended.load(Ordering::SeqCst),
            tap_calls,
            "{change:?}: the tap forgets the picture only when the whole share ended"
        );
    }
}

#[tokio::test]
async fn a_stream_share_reports_whether_it_went_live_on_this_poll() {
    for ready in [true, false] {
        let mut controls = controls();
        controls.share_mut().stream_ready = ready;
        let mut session = session(Vec::new());

        let changed = controls.start_stream_share_if_ready(&mut session).await;

        assert_eq!(changed, ready);
    }
}

#[tokio::test]
async fn the_follow_tab_poll_reports_whether_the_share_moved() {
    for moved in [true, false] {
        let mut controls = controls();
        controls.share_mut().follow = moved;

        let changed = controls.follow_share_audio(NOW).await;

        assert_eq!(changed, moved);
    }
}

#[tokio::test]
async fn stopping_the_screen_share_stops_the_share_and_tells_the_tap() {
    let tap = Arc::new(Tap::default());
    let mut controls = controls().with_media_tap(as_tap(&tap));
    let mut session = session(Vec::new());

    controls.stop_screen_share(&mut session).await;

    assert_eq!(controls.share().stops, 1, "the share is stopped");
    assert_eq!(
        tap.share_ended.load(Ordering::SeqCst),
        1,
        "the tap forgets the last picture"
    );
}

#[tokio::test]
async fn begin_captures_only_the_tracks_the_session_publishes() {
    let mut controls = controls();
    let mut session = session(vec![TrackKind::Camera]);
    session.join(NOW).await.unwrap();

    controls.begin(&mut session).await.unwrap();

    let published: Vec<TrackKind> = session.published().iter().map(|(kind, _)| *kind).collect();
    assert_eq!(
        published,
        [TrackKind::Camera],
        "no microphone was published"
    );
    assert!(controls.status().camera_live);
    assert!(
        !controls.status().microphone_live,
        "a microphone the session never published is not captured"
    );
}

/// How much of the share the tap was told may go out, over a run of `requests`.
async fn cuts(controls: Controls, requests: Vec<CallControlRequest>) -> Vec<ShareCut> {
    let tap = Arc::new(Tap::default());
    let mut controls = controls.with_media_tap(as_tap(&tap));
    let mut session = session(Vec::new());
    for request in requests {
        // A refused start is what one of the tests is about.
        let _ = controls.apply(&mut session, request, NOW).await;
        let told = tap.cuts.lock().unwrap().last().copied().unwrap_or_default();
        assert_eq!(controls.status().screen_cut, told, "the user is told the same");
    }
    tap.cuts.lock().unwrap().clone()
}

const HELD: ShareCut = ShareCut {
    sends: ShareSends::Nothing,
    choosing: true,
};

#[tokio::test]
async fn a_share_of_a_part_is_held_before_it_starts_and_sends_the_part_once_marked() {
    let sent = cuts(
        controls(),
        vec![
            CallControlRequest::CutShare(CutShare::Hold),
            CallControlRequest::StartScreenShare,
            CallControlRequest::CutShare(CutShare::Send(Some(SharePart::LEFT_HALF))),
            // Asking again while it is up holds nothing back.
            CallControlRequest::CutShare(CutShare::Hold),
            CallControlRequest::CutShare(CutShare::Choose(false)),
            CallControlRequest::CutShare(CutShare::Send(None)),
        ],
    )
    .await;
    let half = ShareCut {
        sends: ShareSends::Part(SharePart::LEFT_HALF),
        choosing: false,
    };
    let marking = ShareCut {
        choosing: true,
        ..half
    };
    assert_eq!(sent, [HELD, half, marking, half, ShareCut::default()]);
}

#[tokio::test]
async fn the_next_share_is_whole_however_the_last_one_ended() {
    let sent = cuts(
        controls(),
        vec![
            CallControlRequest::CutShare(CutShare::Hold),
            CallControlRequest::StartScreenShare,
            CallControlRequest::StopScreenShare,
        ],
    )
    .await;
    assert_eq!(sent, [HELD, ShareCut::default()]);

    let mut refusing = controls();
    refusing.share_mut().picker = Picker::Closed;
    let sent = cuts(
        refusing,
        vec![
            CallControlRequest::CutShare(CutShare::Hold),
            CallControlRequest::StartScreenShare,
        ],
    )
    .await;
    assert_eq!(sent, [HELD, ShareCut::default()]);
}

/// A pause holds the share's tracks back at the session's writer and nothing else, and ends
/// with the share, so the next one runs from the start.
#[tokio::test]
async fn a_pause_holds_the_share_back_until_it_is_lifted_or_the_share_ends() {
    let mut controls = controls();
    let mut session = session(vec![TrackKind::Microphone]);
    session.join(NOW).await.unwrap();
    let pause = |on| CallControlRequest::SetSharePaused(on);

    controls.apply(&mut session, pause(true), NOW).await.unwrap();
    assert!(!controls.status().screen_paused, "nothing is shared yet");

    controls.share_mut().live = true;
    controls.apply(&mut session, pause(true), NOW).await.unwrap();
    assert!(controls.status().screen_paused);
    let writer = session.media_writer().unwrap();
    assert!(writer.paused(TrackKind::Screen));
    assert!(writer.paused(TrackKind::ScreenAudio));
    assert!(!writer.paused(TrackKind::Microphone));
    assert!(!writer.paused(TrackKind::Camera));
    assert!(
        Arc::ptr_eq(&writer, &session.media_writer().unwrap()),
        "one transport is one writer, or the pipeline would take each call for a new one"
    );

    controls.apply(&mut session, pause(false), NOW).await.unwrap();
    assert!(!controls.status().screen_paused);
    assert!(!writer.paused(TrackKind::Screen));

    controls.apply(&mut session, pause(true), NOW).await.unwrap();
    controls
        .apply(&mut session, CallControlRequest::StopScreenShare, NOW)
        .await
        .unwrap();
    assert!(!controls.status().screen_paused);
    assert!(!writer.paused(TrackKind::Screen), "the next share runs");
}
