//! The share half of the call controls: the one [`ShareControl`] implementation the app has.
//!
//! [`photon_core::call::controls::CallControls`] knows nothing of screens; everything a share needs
//! (the capture, the indicator, the audio, "Follow active tab", a stream from another app) sits
//! behind the [`ShareControl`] seam, and [`AppShare`] is what plugs the share code into it.
//!
//! Decided overnight, review: a screen share is started by whoever holds the platform's screen
//! backend (`ScreenShare::start`, fed by [`AppShare::screen_sinks`]) and then handed over with
//! [`AppShare::adopt_share`]. From then on the controls own it: they report it in
//! `ControlsStatus::screen_live`, end it when the capture reports its source gone, and stop it
//! on leave. A UI starts and stops a share with `CallControlRequest::StartScreenShare` and
//! `StopScreenShare`, and the controls hold the platform's screen backends ([`ScreenBackends`])
//! to run the whole start themselves: the platform picker, the indicator, the video track, then
//! the share audio when the source carries any. A failed audio start leaves the share running
//! without audio; a failed or cancelled start leaves the call untouched and is reported in
//! `ControlsStatus::screen_error`.
//!
//! Decided, review: "Follow active tab" is off by default and lives as long as the controls do,
//! so it outlasts a share but not the app. While it is on, [`ShareControl::follow_audio`] (run
//! on the call's 1 s tick) moves a share of one application stream to whichever stream of that
//! application is playing, by swapping the capture under the published track; see
//! [`super::follow`] for when it moves.
//!
//! The user may take their time over the picker, and the call must go on meanwhile: a pick that is
//! not over at once is kept in [`AppShare`], and the share starts on the call's loop once it is
//! ([`ShareControl::start_screen_if_picked`]). Stopping, or leaving the call, drops the pick.
//!
//! Decided, spec 012: a share can also come from a stream another app sends already encoded
//! (OBS over WHIP), started when the controls hold a provider ([`AppShare::with_stream_shares`]).
//! The indicator goes up at the ask; the tracks are published on the call's tick once the stream
//! sends its first picture. From then on it is the share like any other: stopping ends it, as it
//! ends a wait. Decided 2026-12-01: while the call is up and nothing is shared, the tick keeps
//! the provider listening on standby, so the stream can connect before or after the ask; nothing
//! goes out until the ask.

use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::{MaybeDone, maybe_done, poll_immediate};
use photon_matrixrtc::sfu_grant::SfuGrantProvider;
use photon_platform::call_media::{CallMediaBackend, TrackKind};
use photon_platform::capture::{AudioFrameSink, VideoFrameSink};
use photon_platform::devices::{AudioDevices, CameraBackend, CameraError};
use photon_platform::encoded_share::EncodedShareOpenError;
use photon_platform::ScreenInput;
use photon_platform::StreamActivity;
use photon_platform::{
    AudioScope, BoxFuture, MaybeSend, ScreenCaptureBackend, ShareAudioBackend, ShareSource,
};
use photon_core::call::controls::ControlsStatus;
use photon_types::MediaDevice;
use thiserror::Error;

use super::audio;
use super::follow::{Follower, key_of};
use super::indicator::{ShareIndicator, ShareIndicatorState};
use super::picker::{PickOutcome, SharePickError, pick_source};
use super::publish::{ScreenShare, ShareEnd, ShareStartError};
use super::sound;
use super::sound::SoundShare;
use photon_core::call::controls::{ShareChange, ShareControl, ShareState, error_chain};
use photon_core::call::session::{CallSession, MembershipPort};
use crate::stream_share::{StreamShares, StreamStartError, StreamStep};

/// The call controls with this share code behind them.
pub type CallControls<A, C> = photon_core::call::controls::CallControls<A, C, AppShare>;

/// Why starting or changing a share failed. One variant per failure site.
#[derive(Debug, Error)]
pub enum ShareError {
    #[error("this call has no screen capture")]
    ScreenUnavailable,
    #[error("choosing what to share failed")]
    ScreenPick(#[source] SharePickError),
    #[error("the user closed the screen picker without choosing")]
    ScreenCancelled,
    #[error("starting the screen share failed")]
    ScreenStart(#[source] ShareStartError),
    #[error("{scope:?} is not one of the share's audio choices")]
    ShareAudioNotOffered { scope: AudioScope },
    #[error("switching the share's audio failed")]
    ShareAudio(#[source] audio::ShareAudioStartError),
    #[error("the camera to share did not open")]
    Camera(#[source] CameraError),
    #[error("sharing the sound failed")]
    Sound(#[source] audio::ShareAudioStartError),
    #[error("this call cannot share a stream from another app")]
    StreamUnavailable,
    #[error("listening for the stream failed")]
    StreamOpen(#[source] EncodedShareOpenError),
    #[error("sharing the stream failed")]
    StreamStart(#[source] StreamStartError),
}

/// The platform's screen capture and the audio that goes with it.
#[derive(Clone)]
pub struct ScreenBackends {
    pub capture: Arc<dyn ScreenCaptureBackend>,
    pub audio: Arc<dyn ShareAudioBackend>,
}

impl std::fmt::Debug for ScreenBackends {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScreenBackends").finish_non_exhaustive()
    }
}

/// The user choosing what to share, and then what they chose.
type Picking = MaybeDone<BoxFuture<'static, Result<PickOutcome, SharePickError>>>;

/// Everything the call controls hold for a screen share.
#[derive(Default)]
pub struct AppShare {
    screen_sinks: Option<(VideoFrameSink, AudioFrameSink)>,
    share: Option<ScreenShare>,
    picking: Option<Picking>,
    /// Sound shared with no picture. Never beside `share`: one share at a time.
    sound: Option<SoundShare>,
    /// The sounds the user may share, as last looked up.
    sounds: Vec<StreamActivity>,
    screen_backends: Option<ScreenBackends>,
    indicator: ShareIndicatorState,
    screen_error: Option<String>,
    share_audio_choices: Vec<AudioScope>,
    follow_active_tab: bool,
    follower: Follower,
    streams: Option<StreamShares>,
    /// The mouse and keyboard of the monitor in `share`, if somebody can be let use them.
    input: Option<Arc<dyn ScreenInput>>,
}

impl AppShare {
    /// Let the user share the stream `streams` provides (OBS over WHIP).
    #[must_use]
    pub fn with_stream_shares(mut self, streams: StreamShares) -> Self {
        self.streams = Some(streams);
        self
    }

    /// Where a screen share's picture and audio go, for [`Self::screen_sinks`].
    #[must_use]
    pub fn with_screen_sinks(mut self, video: VideoFrameSink, audio: AudioFrameSink) -> Self {
        self.screen_sinks = Some((video, audio));
        self
    }

    /// The platform's screen capture, for `CallControlRequest::StartScreenShare`. Needs
    /// [`Self::with_screen_sinks`] too.
    #[must_use]
    pub fn with_screen_backends(mut self, backends: ScreenBackends) -> Self {
        self.screen_backends = Some(backends);
        self
    }

    /// The sinks to start a share with (picture, audio), when the call has a pipeline for them.
    #[must_use]
    pub fn screen_sinks(&self) -> Option<(VideoFrameSink, AudioFrameSink)> {
        self.screen_sinks.clone()
    }

    /// Takes over a started share. A share already held is returned so the caller can stop it.
    pub fn adopt_share(&mut self, share: ScreenShare) -> Option<ScreenShare> {
        self.input = None;
        self.share.replace(share)
    }

    async fn stop_share<M, G, S>(&mut self, session: &mut CallSession<M, G, S>, reason: ShareEnd)
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
    {
        self.picking = None;
        self.indicator.clear();
        self.input = None;
        self.share_audio_choices.clear();
        self.follower.reset();
        if let Some(sound) = self.sound.take() {
            sound.stop(session).await;
        }
        // A stream share asked for and not yet live is withdrawn; its source stays on standby.
        if let Some(streams) = self.streams.as_mut() {
            streams.withdraw();
        }
        if let Some(share) = self.share.take()
            && let Err(error) = share.stop(session, reason).await
        {
            tracing::warn!(%error, ?reason, "the screen share did not stop cleanly");
        }
    }

    async fn start_screen_share<M, G, S>(
        &mut self,
        session: &mut CallSession<M, G, S>,
    ) -> Result<(), ShareError>
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
    {
        // One share at a time: a stream waiting for its first picture counts.
        if self.is_taken() {
            return Ok(());
        }
        let (Some(backends), Some(_)) = (self.screen_backends.as_ref(), self.screen_sinks.as_ref())
        else {
            return Err(ShareError::ScreenUnavailable);
        };
        let capture = Arc::clone(&backends.capture);
        self.picking = Some(maybe_done(Box::pin(
            async move { pick_source(&*capture).await },
        )));
        // Asked at once: a browser only opens its picker during the user's own click.
        poll_immediate(Box::pin(self.screen_picked())).await;
        self.share_picked(session).await.unwrap_or(Ok(()))
    }

    /// Shares what the user chose. `None` while they are choosing, or were not asked.
    async fn share_picked<M, G, S>(
        &mut self,
        session: &mut CallSession<M, G, S>,
    ) -> Option<Result<(), ShareError>>
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
    {
        let picked = Pin::new(self.picking.as_mut()?).take_output()?;
        self.picking = None;
        Some(match picked {
            Ok(PickOutcome::Chosen(source)) => self.share_source(session, source).await,
            Ok(PickOutcome::Cancelled) => Err(ShareError::ScreenCancelled),
            Err(error) => Err(ShareError::ScreenPick(error)),
        })
    }

    async fn share_source<M, G, S>(
        &mut self,
        session: &mut CallSession<M, G, S>,
        source: ShareSource,
    ) -> Result<(), ShareError>
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
    {
        let (Some(backends), Some((video_sink, audio_sink))) =
            (self.screen_backends.clone(), self.screen_sinks())
        else {
            return Err(ShareError::ScreenUnavailable);
        };
        // Up before the first frame: the user is told what goes out before it does.
        let scope = backends.audio.scope_for(&source);
        let mut choices = backends.audio.choices(&source);
        if scope != AudioScope::NoAudio && !choices.contains(&scope) {
            choices.insert(0, scope.clone());
        }
        self.share_audio_choices = choices;
        self.indicator
            .show(ShareIndicator::for_share(source.clone(), scope));
        let input = backends.capture.input_of(&source);
        let mut share =
            match ScreenShare::start(&*backends.capture, session, source, video_sink).await {
                Ok(share) => share,
                Err(error) => {
                    self.indicator.clear();
                    self.share_audio_choices.clear();
                    return Err(ShareError::ScreenStart(error));
                }
            };
        match audio::start(&*backends.audio, session, &self.indicator, audio_sink).await {
            Ok(Some(share_audio)) => share.attach_audio(share_audio),
            Ok(None) => {}
            Err(error) => {
                tracing::warn!(%error, "the screen share continues without audio");
                // The indicator promised audio; none is published, so it must say so.
                if let Some(shown) = self.indicator.current().cloned() {
                    self.indicator.show(shown.without_audio());
                }
            }
        }
        self.share = Some(share);
        self.input = input;
        self.follower.reset();
        Ok(())
    }

    /// Whether anything goes out: a picture, or sound alone.
    const fn is_sharing(&self) -> bool {
        self.share.is_some() || self.sound.is_some()
    }

    /// Whether a share is live or on its way, so another cannot start.
    fn is_taken(&self) -> bool {
        self.is_sharing()
            || self.picking.is_some()
            || self.streams.as_ref().is_some_and(StreamShares::waiting)
    }

    async fn start_camera_share<M, G, S>(
        &mut self,
        session: &mut CallSession<M, G, S>,
        cameras: &impl CameraBackend,
        device: &MediaDevice,
    ) -> Result<(), ShareError>
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
    {
        if self.is_taken() {
            return Ok(());
        }
        let Some((sink, _)) = self.screen_sinks() else {
            return Err(ShareError::ScreenUnavailable);
        };
        // Up before the first frame: the user is told what goes out before it does.
        self.indicator.show(ShareIndicator::for_camera(&device.label));
        let opened = cameras.start(Some(device.id.clone()), sink).await;
        let started = match opened {
            Ok(capture) => ScreenShare::start_camera(session, capture)
                .await
                .map_err(ShareError::ScreenStart),
            Err(error) => Err(ShareError::Camera(error)),
        };
        match started {
            Ok(share) => {
                self.share = Some(share);
                Ok(())
            }
            Err(error) => {
                self.indicator.clear();
                Err(error)
            }
        }
    }

    async fn start_sound_share<M, G, S>(
        &mut self,
        session: &mut CallSession<M, G, S>,
        scope: AudioScope,
    ) -> Result<(), ShareError>
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
    {
        if self.is_taken() {
            return Ok(());
        }
        let (Some(backends), Some((_, sink))) = (self.screen_backends.clone(), self.screen_sinks())
        else {
            return Err(ShareError::ScreenUnavailable);
        };
        if !self.sounds.iter().any(|sound| sound.scope == scope) {
            return Err(ShareError::ShareAudioNotOffered { scope });
        }
        // Up before the first sound: the user is told what goes out before it does.
        self.indicator.show(ShareIndicator::for_sound(scope));
        match SoundShare::start(&*backends.audio, session, &self.indicator, sink).await {
            Ok(sound) => {
                self.sound = Some(sound);
                self.share_audio_choices =
                    self.sounds.iter().map(|sound| sound.scope.clone()).collect();
                Ok(())
            }
            Err(error) => {
                self.indicator.clear();
                Err(ShareError::Sound(error))
            }
        }
    }

    /// Switches the sound shared alone to `scope`, under the published track.
    async fn switch_sound(&mut self, scope: AudioScope) -> Result<(), ShareError> {
        let (Some(backends), Some((_, sink))) = (self.screen_backends.clone(), self.screen_sinks())
        else {
            return Err(ShareError::ScreenUnavailable);
        };
        let (Some(sound), Some(shown)) = (self.sound.as_mut(), self.indicator.current().cloned())
        else {
            return Ok(());
        };
        if !self.share_audio_choices.contains(&scope) {
            return Err(ShareError::ShareAudioNotOffered { scope });
        }
        self.indicator.show(shown.clone().with_audio(scope.clone()));
        if let Err(error) = sound.switch(&*backends.audio, scope, sink).await {
            self.indicator.show(shown);
            return Err(ShareError::ShareAudio(error));
        }
        Ok(())
    }

    async fn start_stream_share(&mut self) -> Result<(), ShareError> {
        let taken = self.is_taken();
        let Some(streams) = self.streams.as_mut() else {
            return Err(ShareError::StreamUnavailable);
        };
        if taken {
            return Ok(());
        }
        streams.open().await.map_err(ShareError::StreamOpen)?;
        self.indicator
            .show(ShareIndicator::for_stream(streams.name()));
        Ok(())
    }

    async fn set_share_audio<M, G, S>(
        &mut self,
        session: &mut CallSession<M, G, S>,
        scope: AudioScope,
    ) -> Result<(), ShareError>
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
    {
        let (Some(backends), Some((_, audio_sink))) =
            (self.screen_backends.clone(), self.screen_sinks())
        else {
            return Err(ShareError::ScreenUnavailable);
        };
        let (Some(share), Some(shown)) = (self.share.as_mut(), self.indicator.current().cloned())
        else {
            return Ok(());
        };
        if shown.audio.scope().unwrap_or(AudioScope::NoAudio) == scope {
            return Ok(());
        }
        if scope != AudioScope::NoAudio && !self.share_audio_choices.contains(&scope) {
            return Err(ShareError::ShareAudioNotOffered { scope });
        }
        self.follower.reset();
        if let Err(error) = share.stop_audio(session).await {
            tracing::warn!(%error, "the old share audio did not stop cleanly");
        }
        // Shown before the new audio starts, so the user is told before it goes out.
        self.indicator.show(shown.with_audio(scope));
        match audio::start(&*backends.audio, session, &self.indicator, audio_sink).await {
            Ok(Some(share_audio)) => share.attach_audio(share_audio),
            Ok(None) => {}
            Err(error) => {
                self.indicator.audio_ended();
                // The stream may be gone: a browser replaces a tab's stream when it reloads.
                self.share_audio_choices = share
                    .source()
                    .map_or_default(|source| backends.audio.choices(source));
                return Err(ShareError::ShareAudio(error));
            }
        }
        Ok(())
    }
}

impl ShareState for AppShare {
    type Error = ShareError;

    fn fill_status(&self, status: &mut ControlsStatus) {
        status.screen_live = self.is_sharing();
        status.screen_picking = self.picking.is_some();
        status.share_sounds = self
            .screen_backends
            .as_ref()
            .filter(|backends| backends.audio.offers_sound_alone())
            .map(|_| self.sounds.clone());
        status.screen_indicator = self.indicator.current().cloned();
        status.screen_error.clone_from(&self.screen_error);
        status.follow_active_tab = self.follow_active_tab;
        status.stream_waiting = self.streams.as_ref().is_some_and(StreamShares::waiting);
        status.stream_offered = self.streams.is_some();
        status.stream_transcoded = self
            .share
            .as_ref()
            .is_some_and(|share| share.feed_label() == "transcode");
        // A stream brings its own mix: there is nothing to choose.
        status.screen_audio_choices = if self.share.as_ref().is_some_and(|s| s.source().is_some()) {
            std::iter::once(AudioScope::NoAudio)
                .chain(self.share_audio_choices.iter().cloned())
                .collect()
        } else if self.sound.is_some() {
            self.share_audio_choices.clone()
        } else {
            Vec::new()
        };
    }

    fn set_error(&mut self, error: Option<String>) {
        self.screen_error = error;
    }

    async fn screen_picked(&mut self) {
        match self.picking.as_mut() {
            Some(picking) => picking.await,
            None => std::future::pending().await,
        }
    }

    fn set_follow_active_tab(&mut self, on: bool) {
        self.follow_active_tab = on;
        self.follower.reset();
    }

    async fn list_sounds(&mut self) {
        if let Some(backends) = &self.screen_backends {
            self.sounds = sound::list(&backends.audio).await;
        }
    }

    fn input(&self) -> Option<Arc<dyn ScreenInput>> {
        self.share.as_ref()?;
        self.input.clone()
    }

    async fn follow_audio(&mut self, now: Duration) -> bool {
        if !self.follow_active_tab {
            return false;
        }
        let (Some(backends), Some((_, sink))) = (self.screen_backends.clone(), self.screen_sinks())
        else {
            return false;
        };
        let (Some(share), Some(shown)) = (self.share.as_mut(), self.indicator.current().cloned())
        else {
            return false;
        };
        let Some(current) = shown.audio.scope().filter(|scope| key_of(scope).is_some()) else {
            self.follower.reset();
            return false;
        };
        let Some(source) = share.source() else {
            return false;
        };
        #[cfg(not(target_arch = "wasm32"))]
        let activity = playing_streams(&backends.audio, source).await;
        #[cfg(target_arch = "wasm32")]
        let activity = backends.audio.stream_activity(source);
        let Some(switch) = self.follower.observe(&current, &activity, now) else {
            return false;
        };
        let Some(share_audio) = share.audio_mut() else {
            return false;
        };
        for stream in &activity {
            if !self.share_audio_choices.contains(&stream.scope) {
                self.share_audio_choices.push(stream.scope.clone());
            }
        }
        // Shown before the new stream is captured, so the user is told before it goes out.
        self.indicator
            .show(shown.clone().with_audio(switch.to.clone()));
        match share_audio
            .switch_capture(&*backends.audio, switch.to.clone(), sink)
            .await
        {
            Ok(()) => {
                tracing::info!(
                    from = key_of(&current),
                    to = key_of(&switch.to),
                    reason = ?switch.reason,
                    "share audio followed the playing stream"
                );
                true
            }
            Err(error) => {
                self.indicator.show(shown);
                self.follower.reset();
                tracing::warn!(
                    to = key_of(&switch.to),
                    error = failure_label(&error),
                    "share audio could not follow the playing stream"
                );
                false
            }
        }
    }
}

// `G` and `S` are `Send` natively so the futures that hold the session are too.
impl<M, G, S> ShareControl<M, G, S> for AppShare
where
    M: CallMediaBackend,
    G: SfuGrantProvider + MaybeSend,
    S: MembershipPort + MaybeSend,
{
    async fn end_if_not_restored(&mut self, session: &mut CallSession<M, G, S>) -> ShareChange {
        let failed = session.take_republish_failed();
        if self.sound.is_some() && failed.contains(&TrackKind::ScreenAudio) {
            self.stop_share(session, ShareEnd::ReconnectLost).await;
            self.screen_error =
                Some("the shared sound could not be restored after reconnecting".to_owned());
            return ShareChange::Ended;
        }
        let Some(share) = self.share.as_mut() else {
            return ShareChange::Unchanged;
        };
        if failed.contains(&TrackKind::Screen) {
            self.stop_share(session, ShareEnd::ReconnectLost).await;
            self.screen_error = Some(
                "the screen share ended: it could not be restored after reconnecting".to_owned(),
            );
            return ShareChange::Ended;
        }
        if failed.contains(&TrackKind::ScreenAudio) && share.audio().is_some() {
            if let Err(error) = share.stop_audio(session).await {
                tracing::warn!(%error, "the share audio did not stop cleanly");
            }
            self.indicator.audio_ended();
            self.screen_error = Some(
                "the screen share continues without audio: it could not be restored after reconnecting"
                    .to_owned(),
            );
            return ShareChange::AudioEnded;
        }
        ShareChange::Unchanged
    }

    async fn end_if_gone(&mut self, session: &mut CallSession<M, G, S>) -> ShareChange {
        let Some(reason) = self.share.as_ref().and_then(ScreenShare::poll_end) else {
            return ShareChange::Unchanged;
        };
        let notice = self.share.as_ref().and_then(ScreenShare::end_notice);
        self.stop_share(session, reason).await;
        if let Some(notice) = notice {
            self.screen_error = Some(format!("the share ended: {notice}"));
        }
        ShareChange::Ended
    }

    async fn start_screen(&mut self, session: &mut CallSession<M, G, S>) -> Result<(), ShareError> {
        self.start_screen_share(session).await
    }

    async fn start_screen_if_picked(
        &mut self,
        session: &mut CallSession<M, G, S>,
    ) -> Option<Result<(), ShareError>> {
        self.share_picked(session).await
    }

    async fn start_camera<C: CameraBackend>(
        &mut self,
        session: &mut CallSession<M, G, S>,
        cameras: &C,
        device: &MediaDevice,
    ) -> Result<(), ShareError> {
        self.start_camera_share(session, cameras, device).await
    }

    async fn start_sound(
        &mut self,
        session: &mut CallSession<M, G, S>,
        scope: AudioScope,
    ) -> Result<(), ShareError> {
        self.start_sound_share(session, scope).await
    }

    async fn start_stream(&mut self) -> Result<(), ShareError> {
        self.start_stream_share().await
    }

    async fn start_stream_if_ready(&mut self, session: &mut CallSession<M, G, S>) -> bool {
        let Some(streams) = self.streams.as_mut() else {
            return false;
        };
        if self.share.is_none() {
            // Listen for the whole call, so the stream can connect before or after the ask.
            streams.standby().await;
        }
        let writer = session.media_writer();
        let screen = self.screen_sinks.as_ref().map(|(video, _)| video.clone());
        let name = streams.name().to_owned();
        match streams.poll_start(session, writer, screen).await {
            StreamStep::Idle | StreamStep::Waiting => false,
            StreamStep::Started(share) => {
                self.share = Some(share);
                self.screen_error = None;
                true
            }
            StreamStep::Ended(end) => {
                self.indicator.clear();
                self.screen_error = Some(format!("{name} ended before sharing: {end}"));
                true
            }
            StreamStep::Failed(error) => {
                self.indicator.clear();
                self.screen_error = Some(error_chain(&ShareError::StreamStart(error)));
                true
            }
        }
    }

    async fn set_audio(
        &mut self,
        session: &mut CallSession<M, G, S>,
        scope: AudioScope,
    ) -> Result<(), ShareError> {
        if self.sound.is_some() {
            return self.switch_sound(scope).await;
        }
        self.set_share_audio(session, scope).await
    }

    async fn stop(&mut self, session: &mut CallSession<M, G, S>) {
        self.stop_share(session, ShareEnd::UserStopped).await;
    }

    async fn leave(&mut self, session: &mut CallSession<M, G, S>) {
        self.stop_share(session, ShareEnd::UserStopped).await;
        if let Some(streams) = self.streams.as_mut() {
            streams.cancel().await;
        }
    }
}

/// Which streams of `source` play, asked off the call loop: listing them waits on the sound
/// server.
#[cfg(not(target_arch = "wasm32"))]
async fn playing_streams(
    backend: &Arc<dyn ShareAudioBackend>,
    source: &photon_platform::ShareSource,
) -> Vec<photon_platform::StreamActivity> {
    let (backend, source) = (Arc::clone(backend), source.clone());
    tokio::task::spawn_blocking(move || backend.stream_activity(&source))
        .await
        .unwrap_or_else(|error| {
            tracing::warn!(%error, "listing the playing streams did not finish");
            Vec::new()
        })
}

/// Why following failed, without the scope: its name holds the tab's title.
const fn failure_label(error: &audio::ShareAudioStartError) -> &'static str {
    use photon_platform::ShareAudioError;
    match error {
        audio::ShareAudioStartError::IndicatorNotShown => "indicator_not_shown",
        audio::ShareAudioStartError::ScopeNotOffered { .. } => "scope_not_offered",
        audio::ShareAudioStartError::Publish(_) => "publish",
        audio::ShareAudioStartError::Capture { source, .. } => match source {
            ShareAudioError::Cancelled => "cancelled",
            ShareAudioError::PermissionDenied => "permission_denied",
            ShareAudioError::ScopeUnavailable { .. } => "stream_unavailable",
            ShareAudioError::Backend { .. } => "backend",
        },
    }
}

/// The builders and hand-over a share-carrying [`CallControls`] has on top of the seam.
pub trait ShareControlsExt: Sized {
    /// Let the user share the stream `streams` provides (OBS over WHIP).
    #[must_use]
    fn with_stream_shares(self, streams: StreamShares) -> Self;

    /// Where a screen share's picture and audio go, for [`Self::screen_sinks`].
    #[must_use]
    fn with_screen_sinks(self, video: VideoFrameSink, audio: AudioFrameSink) -> Self;

    /// The platform's screen capture, for `CallControlRequest::StartScreenShare`. Needs
    /// [`Self::with_screen_sinks`] too.
    #[must_use]
    fn with_screen_backends(self, backends: ScreenBackends) -> Self;

    /// The sinks to start a share with (picture, audio), when the call has a pipeline for them.
    #[must_use]
    fn screen_sinks(&self) -> Option<(VideoFrameSink, AudioFrameSink)>;

    /// Takes over a started share. A share already held is returned so the caller can stop it.
    fn adopt_share(&mut self, share: ScreenShare) -> Option<ScreenShare>;
}

impl<A: AudioDevices, C: CameraBackend> ShareControlsExt for CallControls<A, C> {
    fn with_stream_shares(mut self, streams: StreamShares) -> Self {
        let share = std::mem::take(self.share_mut());
        *self.share_mut() = share.with_stream_shares(streams);
        self
    }

    fn with_screen_sinks(mut self, video: VideoFrameSink, audio: AudioFrameSink) -> Self {
        let share = std::mem::take(self.share_mut());
        *self.share_mut() = share.with_screen_sinks(video, audio);
        self
    }

    fn with_screen_backends(mut self, backends: ScreenBackends) -> Self {
        let share = std::mem::take(self.share_mut());
        *self.share_mut() = share.with_screen_backends(backends);
        self
    }

    fn screen_sinks(&self) -> Option<(VideoFrameSink, AudioFrameSink)> {
        self.share().screen_sinks()
    }

    fn adopt_share(&mut self, share: ScreenShare) -> Option<ScreenShare> {
        self.share_mut().adopt_share(share)
    }
}
