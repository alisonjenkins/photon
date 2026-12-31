//! What a speaker plays, from every app, on Windows.
//!
//! Windows hands out a speaker's mix to whoever opens the speaker for capture, which `cpal`
//! does when asked for an input stream on an output device. Nothing comes while nothing plays.

use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, TrySendError, sync_channel};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream};
use photon_types::AudioFrame;

use crate::audio_playback::stream_is_lost;
use crate::speakers::{find_speaker, system_host};

/// How many buffers may wait. Windows hands one over about every 10 ms, and sound that is
/// later than this is of no use to the echo canceller.
const WAITING: usize = 32;

/// Why a speaker cannot be listened to.
#[derive(Debug, thiserror::Error)]
pub enum LoopbackError {
    #[error("there is no speaker")]
    NoSpeaker,
    #[error("could not ask the speaker what it plays: {0}")]
    Config(#[source] cpal::Error),
    #[error("the speaker plays {0:?} samples, not F32")]
    SampleFormat(SampleFormat),
    #[error("could not open the speaker for listening: {0}")]
    Open(#[source] cpal::Error),
    #[error("could not start listening to the speaker: {0}")]
    Start(#[source] cpal::Error),
}

/// A speaker being listened to, until dropped.
pub struct SpeakerLoopback {
    frames: Receiver<AudioFrame>,
    lost: Arc<AtomicBool>,
    ended: Cell<bool>,
    _stream: Stream,
}

impl SpeakerLoopback {
    /// Listens to the speaker with that id, or like playback to the default one if there is
    /// no such speaker or it does not open.
    pub fn start(speaker: Option<&str>) -> Result<Self, LoopbackError> {
        if let Some(device) = speaker.and_then(find_speaker) {
            match Self::start_on(&device) {
                Ok(started) => return Ok(started),
                Err(error) => {
                    tracing::warn!(%error, "hearing the default speaker, not the picked one");
                }
            }
        }
        let device = system_host()
            .default_output_device()
            .ok_or(LoopbackError::NoSpeaker)?;
        Self::start_on(&device)
    }

    fn start_on(device: &cpal::Device) -> Result<Self, LoopbackError> {
        let supported = device
            .default_output_config()
            .map_err(LoopbackError::Config)?;
        if supported.sample_format() != SampleFormat::F32 {
            return Err(LoopbackError::SampleFormat(supported.sample_format()));
        }
        let config = supported.config();
        let (sample_rate, channels) = (config.sample_rate, config.channels);
        let (sender, frames) = sync_channel(WAITING);
        let lost = Arc::new(AtomicBool::new(false));
        let reported = Arc::clone(&lost);
        let mut told_length = false;
        let stream = device
            .build_input_stream(
                config,
                move |data: &[f32], _: &cpal::InputCallbackInfo| {
                    if !told_length {
                        told_length = true;
                        tracing::debug!(samples = data.len(), "first sound from the speaker");
                    }
                    let frame = AudioFrame {
                        sample_rate,
                        channels,
                        data: data.to_vec(),
                        timestamp_us: 0,
                    };
                    if matches!(sender.try_send(frame), Err(TrySendError::Full(_))) {
                        tracing::trace!("dropped sound from the speaker, too much is waiting");
                    }
                },
                move |error: cpal::Error| {
                    let lost = stream_is_lost(error.kind());
                    tracing::warn!(%error, lost, "trouble hearing the speaker");
                    if lost {
                        reported.store(true, Ordering::Release);
                    }
                },
                None,
            )
            .map_err(LoopbackError::Open)?;
        stream.play().map_err(LoopbackError::Start)?;
        tracing::debug!(sample_rate, channels, "listening to the speaker");
        Ok(Self {
            frames,
            lost,
            ended: Cell::new(false),
            _stream: stream,
        })
    }

    /// What it plays next, or `None` if nothing comes `within` that long.
    pub fn next(&self, within: Duration) -> Option<AudioFrame> {
        match self.frames.recv_timeout(within) {
            Ok(frame) => Some(frame),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => {
                self.ended.set(true);
                None
            }
        }
    }

    /// Whether nothing will come from it any more.
    pub fn failed(&self) -> bool {
        self.ended.get() || self.lost.load(Ordering::Acquire)
    }
}
