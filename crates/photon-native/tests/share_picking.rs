//! Choosing what to share while the call goes on: the picker may stay open as long as the user
//! likes, and the share starts once they have chosen. Headless over the platform fakes.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a test that cannot set up should stop")]

use std::sync::Arc;
use std::time::Duration;

use photon_core::call::controls::CallControlRequest;
use photon_core::call::session::CallSession;
use photon_core::call::session::CallSessionConfig;
use photon_core::call::session::MembershipPort;
use photon_core::call::state::ReconnectPolicy;
use photon_matrixrtc::membership_send::SendError;
use photon_matrixrtc::sfu_grant::GrantRequest;
use photon_matrixrtc::sfu_grant::Jwt;
use photon_matrixrtc::sfu_grant::SfuGrant;
use photon_matrixrtc::sfu_grant::SfuGrantError;
use photon_matrixrtc::sfu_grant::SfuGrantProvider;
use photon_native::share::control::CallControls;
use photon_native::share::control::ScreenBackends;
use photon_native::share::control::ShareControlsExt as _;
use photon_platform::AudioFrameSink;
use photon_platform::BoxFuture;
use photon_platform::CaptureHandle;
use photon_platform::CaptureStartError;
use photon_platform::PickError;
use photon_platform::PickRequest;
use photon_platform::ScreenCaptureBackend;
use photon_platform::ScreenCaptureCaps;
use photon_platform::ShareSource;
use photon_platform::SourceChooser;
use photon_platform::SourcePrompt;
use photon_platform::VideoFrameSink;
use photon_platform::call_media::TrackKind;
use photon_platform::fake::FakeAudioDevices;
use photon_platform::fake::FakeCallMedia;
use photon_platform::fake::FakeCamera;
use photon_platform::fake::FakeScreenCapture;
use photon_platform::fake::FakeShareAudio;

struct Grants;

impl SfuGrantProvider for Grants {
    async fn grant(&self, _request: &GrantRequest) -> Result<SfuGrant, SfuGrantError> {
        Ok(SfuGrant {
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

fn monitor() -> ShareSource {
    ShareSource::Monitor {
        id: "monitor-1".to_owned(),
        name: "Desk".to_owned(),
    }
}

/// A capture whose picker is the app's own, open until the test answers it.
struct Asks {
    inner: FakeScreenCapture,
    chooser: SourceChooser,
}

impl ScreenCaptureBackend for Asks {
    fn capabilities(&self) -> ScreenCaptureCaps {
        self.inner.capabilities()
    }

    fn pick(&self, _request: PickRequest) -> BoxFuture<'_, Result<ShareSource, PickError>> {
        Box::pin(self.chooser.ask(vec![monitor()]))
    }

    fn start(
        &self,
        source: ShareSource,
        sink: VideoFrameSink,
    ) -> BoxFuture<'_, Result<CaptureHandle, CaptureStartError>> {
        self.inner.start(source, sink)
    }
}

struct Rig {
    session: CallSession<FakeCallMedia, Grants, Membership>,
    controls: CallControls<FakeAudioDevices, FakeCamera>,
    chooser: SourceChooser,
}

impl Rig {
    /// A call that is up, with the picker open.
    async fn picking() -> Self {
        let mut session = CallSession::new(
            FakeCallMedia::default(),
            Grants,
            Membership,
            CallSessionConfig {
                grant_request: GrantRequest {
                    room_id: "!room:example.test".to_owned(),
                    device_id: "DEVICE".to_owned(),
                },
                publish: vec![],
                reconnect: ReconnectPolicy::default(),
            },
        );
        let chooser = SourceChooser::default();
        let audio_sink: AudioFrameSink = Arc::new(|_frame| {});
        let video_sink: VideoFrameSink = Arc::new(|_frame| {});
        let controls = CallControls::new(
            FakeAudioDevices::default(),
            FakeCamera::default(),
            Arc::clone(&audio_sink),
            Arc::clone(&video_sink),
        )
        .with_screen_sinks(video_sink, audio_sink)
        .with_screen_backends(ScreenBackends {
            capture: Arc::new(Asks {
                inner: FakeScreenCapture::default(),
                chooser: chooser.clone(),
            }),
            audio: Arc::new(FakeShareAudio::default()),
        });
        session.join(Duration::ZERO).await.unwrap();
        let mut rig = Self {
            session,
            controls,
            chooser,
        };
        rig.ask(CallControlRequest::StartScreenShare).await;
        rig
    }

    async fn ask(&mut self, request: CallControlRequest) {
        let asked = self
            .controls
            .apply(&mut self.session, request, Duration::ZERO);
        tokio::time::timeout(Duration::from_secs(5), asked)
            .await
            .expect("the call must not wait for the picker")
            .unwrap();
    }

    fn prompt(&self) -> SourcePrompt {
        self.chooser.prompt().unwrap()
    }

    /// What the call's loop does once the user has answered.
    async fn answered(&mut self) -> bool {
        tokio::time::timeout(Duration::from_secs(5), self.controls.screen_picked())
            .await
            .unwrap();
        self.controls
            .start_screen_share_if_picked(&mut self.session)
            .await
    }

    fn shares_screen(&self) -> bool {
        self.session
            .published()
            .iter()
            .any(|(kind, _)| *kind == TrackKind::Screen)
    }
}

#[tokio::test]
async fn the_share_starts_once_the_user_has_chosen() {
    let mut rig = Rig::picking().await;
    assert!(rig.controls.status().screen_picking);
    assert!(!rig.controls.status().screen_live);
    assert!(!rig.shares_screen());

    assert!(rig.chooser.choose(rig.prompt().id, &monitor()));
    assert!(rig.answered().await);

    assert!(rig.shares_screen());
    assert!(rig.controls.status().screen_live);
    assert!(!rig.controls.status().screen_picking);
}

#[tokio::test]
async fn the_microphone_still_answers_while_the_picker_is_open() {
    let mut rig = Rig::picking().await;
    rig.ask(CallControlRequest::SetMuted(false)).await;
    assert!(rig.controls.status().microphone_live);
    rig.ask(CallControlRequest::SetMuted(true)).await;
    assert!(!rig.controls.status().microphone_live);
    assert!(rig.controls.status().screen_picking);
}

#[tokio::test]
async fn nothing_starts_before_the_user_has_chosen() {
    let mut rig = Rig::picking().await;
    let started = rig
        .controls
        .start_screen_share_if_picked(&mut rig.session)
        .await;
    assert!(!started);
    assert!(rig.controls.status().screen_picking);
}

#[tokio::test]
async fn asking_again_keeps_the_open_picker() {
    let mut rig = Rig::picking().await;
    let open = rig.prompt();
    rig.ask(CallControlRequest::StartScreenShare).await;
    assert_eq!(rig.prompt().id, open.id);
}

#[tokio::test]
async fn stopping_closes_the_picker() {
    let mut rig = Rig::picking().await;
    rig.ask(CallControlRequest::StopScreenShare).await;
    assert!(rig.chooser.prompt().is_none());
    assert!(!rig.controls.status().screen_picking);
}

#[tokio::test]
async fn leaving_the_call_closes_the_picker() {
    let mut rig = Rig::picking().await;
    rig.controls
        .leave(&mut rig.session, Duration::ZERO)
        .await
        .unwrap();
    assert!(rig.chooser.prompt().is_none());
    assert!(!rig.controls.status().screen_picking);
}

#[tokio::test]
async fn cancelling_shares_nothing_and_says_so() {
    let mut rig = Rig::picking().await;
    assert!(rig.chooser.cancel(rig.prompt().id));
    assert!(rig.answered().await);
    assert!(!rig.shares_screen());
    let status = rig.controls.status();
    assert!(!status.screen_picking);
    assert!(status.screen_error.is_some());
}
