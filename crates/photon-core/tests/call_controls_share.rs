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

use elementium_matrixrtc::membership_send::SendError;
use elementium_matrixrtc::sfu_grant::{
    GrantRequest, Jwt, SfuGrant as GrantReply, SfuGrantError, SfuGrantProvider,
};
use elementium_platform::call_media::{MediaWriter, TrackKind, TransportStats};
use elementium_platform::capture::{AudioFrameSink, VideoFrameSink};
use elementium_platform::fake::{FakeAudioDevices, FakeCallMedia, FakeCamera};
use elementium_platform::{AudioScope, MaybeSend};
use photon_core::call::controls::{
    CallControls, ControlsStatus, MediaTap, ShareChange, ShareControl, ShareState, error_chain,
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
    }
}

/// A screen share the test scripts: what each end and start check answers, and what the
/// controls asked of it.
struct Share {
    not_restored: ShareChange,
    gone: ShareChange,
    stream_ready: bool,
    follow: bool,
    stops: usize,
}

impl Default for Share {
    fn default() -> Self {
        Self {
            not_restored: ShareChange::Unchanged,
            gone: ShareChange::Unchanged,
            stream_ready: false,
            follow: false,
            stops: 0,
        }
    }
}

#[derive(Debug, thiserror::Error)]
#[error("no screen share is started in these tests")]
struct ShareError;

impl ShareState for Share {
    type Error = ShareError;

    fn fill_status(&self, _status: &mut ControlsStatus) {}

    fn set_error(&mut self, _error: Option<String>) {}

    fn set_follow_active_tab(&mut self, _on: bool) {}

    async fn follow_audio(&mut self, _now: Duration) -> bool {
        self.follow
    }
}

// Plain `ready` futures: an `async fn` here would capture the session borrow, which is not `Send`.
impl<M, G, S> ShareControl<M, G, S> for Share
where
    M: elementium_platform::call_media::CallMediaBackend,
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
    let controls = controls().with_media_tap(Arc::clone(&tap) as Arc<dyn MediaTap>);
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
    let controls = controls().with_media_tap(Arc::clone(&tap) as Arc<dyn MediaTap>);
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
