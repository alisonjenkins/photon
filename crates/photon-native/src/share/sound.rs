//! Sharing the sound of an application with no picture beside it (spec 021 B45).
//!
//! The sound is the share-audio track a screen share would carry, published by itself. The
//! rules of [`super::audio`] hold: it starts only from what the indicator shows, and only with
//! a scope the backend can capture without Photon's own playback.

use std::sync::Arc;

use photon_platform::AudioFrameSink;
use photon_platform::AudioScope;
use photon_platform::ShareAudioBackend;
use photon_platform::StreamActivity;

use super::audio;
use super::audio::ShareAudio;
use super::audio::ShareAudioStartError;
use super::indicator::ShareIndicatorState;
use super::publish::ShareTransport;

/// A sound that is captured and published, with no picture.
#[derive(Debug)]
pub struct SoundShare(ShareAudio);

impl SoundShare {
    /// Captures and publishes the sound the indicator is showing.
    ///
    /// # Errors
    /// As [`audio::start`], and [`ShareAudioStartError::IndicatorNotShown`] when what is shown
    /// carries no sound. Nothing is captured or published then.
    pub async fn start<B, T>(
        backend: &B,
        transport: &mut T,
        indicator: &ShareIndicatorState,
        sink: AudioFrameSink,
    ) -> Result<Self, ShareAudioStartError>
    where
        B: ShareAudioBackend + ?Sized,
        T: ShareTransport,
    {
        audio::start(backend, transport, indicator, sink)
            .await?
            .map(Self)
            .ok_or(ShareAudioStartError::IndicatorNotShown)
    }

    /// Shares `scope` instead, under the published track.
    ///
    /// # Errors
    /// As [`ShareAudio::switch_capture`]; the old sound goes on.
    pub async fn switch<B>(
        &mut self,
        backend: &B,
        scope: AudioScope,
        sink: AudioFrameSink,
    ) -> Result<(), ShareAudioStartError>
    where
        B: ShareAudioBackend + ?Sized,
    {
        if *self.0.scope() == scope {
            return Ok(());
        }
        self.0.switch_capture(backend, scope, sink).await
    }

    /// Stops the capture and takes the track out of the call.
    pub async fn stop<T: ShareTransport>(self, transport: &mut T) {
        if let Err(error) = self.0.stop(transport).await {
            tracing::warn!(%error, "the shared sound did not stop cleanly");
        }
    }
}

/// The sounds `backend` can share alone, asked off the call loop: listing them waits on the
/// sound server.
#[cfg(not(target_arch = "wasm32"))]
pub async fn list(backend: &Arc<dyn ShareAudioBackend>) -> Vec<StreamActivity> {
    let backend = Arc::clone(backend);
    tokio::task::spawn_blocking(move || backend.sounds())
        .await
        .unwrap_or_else(|error| {
            tracing::warn!(%error, "listing the sounds to share did not finish");
            Vec::new()
        })
}

/// The sounds `backend` can share alone.
#[cfg(target_arch = "wasm32")]
#[allow(clippy::unused_async, reason = "the native twin waits")]
pub async fn list(backend: &Arc<dyn ShareAudioBackend>) -> Vec<StreamActivity> {
    backend.sounds()
}
