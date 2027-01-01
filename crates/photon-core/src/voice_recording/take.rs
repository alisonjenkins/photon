//! One recording: the microphone, and the thread that encodes what it hears.

use std::sync::Arc;
use std::sync::Weak;
use std::sync::mpsc::Receiver;
use std::sync::mpsc::Sender;
use std::sync::mpsc::channel;
use std::time::Duration;

use futures_channel::oneshot;
use photon_api::DraftId;
use photon_api::strings::MessageId;
use photon_api::voice_recording::RecordingState;
use photon_platform::call_encode::AudioTuning;
use photon_platform::call_encode::CallAudioEncoder;
use photon_platform::call_encode::CallEncoders;
use photon_platform::capture::AudioFrameSink;
use photon_platform::capture::CaptureHandle;
use photon_platform::voice_player::VoiceClip;
use photon_platform::voice_player::VoicePacket;
use photon_types::AudioFrame;

use super::Recorded;
use super::VoiceRecorder;
use crate::call::controls::error_chain;
use crate::call::controls::microphone_error_message;
use crate::device_check::CheckDevices;
use crate::device_check::Meter;
use crate::ogg_opus;

/// Opus's own rate.
const RATE: u32 = 48_000;
/// The samples in one packet of 20 ms.
const PACKET: usize = 960;
const PACKET_SAMPLES: u32 = 960;
/// The most packets kept: an hour.
const MOST_PACKETS: usize = 180_000;
/// How many steps of loudness go with the message, as other clients send.
const STEPS: usize = 100;
/// The loudest a step can be.
const LOUDEST: f32 = 1024.0;

enum Heard {
    Sound(AudioFrame),
    End,
}

/// A recording under way.
pub(super) struct Take {
    sound: Sender<Heard>,
    microphone: Option<CaptureHandle>,
    recorded: oneshot::Receiver<Option<Recorded>>,
}

impl Take {
    /// Hear nothing more. Gives the microphone back, for the caller to drop.
    pub(super) fn end(&mut self) -> Option<CaptureHandle> {
        let _ = self.sound.send(Heard::End);
        self.microphone.take()
    }

    /// What was recorded, once it is encoded to its end; `None` when that is nothing.
    pub(super) async fn recorded(mut self) -> Option<Recorded> {
        drop(self.end());
        self.recorded.await.ok().flatten()
    }
}

/// Record for `draft` with `microphone`, or the system's when that one is away.
pub async fn record(
    recorder: Arc<VoiceRecorder>,
    devices: CheckDevices,
    microphone: Option<String>,
    draft: DraftId,
) {
    let turn = recorder.begin(&draft);
    let fail = |why| recorder.show(turn, |shown| shown.state = RecordingState::Failed(why));
    let (sound, heard) = channel();
    let (done, result) = oneshot::channel();
    let encoder = match devices.encoders.opus_encoder(RATE, 1, AudioTuning::Voice) {
        Ok(encoder) => encoder,
        Err(error) => {
            tracing::warn!(error = %error_chain(&error), "no encoder for a voice message");
            return fail(MessageId::MicrophoneDidNotStart);
        }
    };
    let mut recording = Recording::new(encoder, Arc::clone(&devices.encoders));
    let told = Arc::downgrade(&recorder);
    let thread = std::thread::Builder::new()
        .name("voice-recording".to_owned())
        .spawn(move || {
            recording.hear_all(&heard, &told, turn);
            // Nobody waits for one that was discarded.
            let _ = done.send(recording.finish());
        });
    if let Err(error) = thread {
        tracing::error!(%error, "no thread to record a voice message");
        return fail(MessageId::MicrophoneDidNotStart);
    }
    let into = sound.clone();
    let sink: AudioFrameSink = Arc::new(move |frame| {
        // After the end nothing listens, and the microphone is about to go.
        let _ = into.send(Heard::Sound(frame));
    });
    let there = devices.audio.list_inputs().await.unwrap_or_default();
    let microphone = microphone.filter(|id| there.iter().any(|device| device.id == *id));
    let take = |microphone| Take {
        sound: sound.clone(),
        microphone,
        recorded: result,
    };
    match devices.audio.start_capture(microphone, sink).await {
        Ok(microphone) => {
            let mut take = Some(take(Some(microphone)));
            recorder.change(|held| {
                if held.turn == turn
                    && let Some(shown) = &mut held.shown
                {
                    shown.state = RecordingState::Recording;
                    held.take = take.take();
                }
            });
            // Given up while it opened: the microphone goes here, outside the lock.
            if let Some(mut unwanted) = take {
                drop(unwanted.end());
            }
        }
        Err(error) => {
            tracing::warn!(error = %error_chain(&error), "the microphone did not open");
            let _ = sound.send(Heard::End);
            fail(microphone_error_message(&error));
        }
    }
}

/// What was heard so far, encoded as it comes.
struct Recording {
    encoder: Box<dyn CallAudioEncoder>,
    encoders: Arc<dyn CallEncoders>,
    /// Sound short of a packet.
    waiting: Vec<f32>,
    packets: Vec<VoicePacket>,
    /// The loudest sample of each packet.
    peaks: Vec<f32>,
    meter: Meter,
}

impl Recording {
    fn new(encoder: Box<dyn CallAudioEncoder>, encoders: Arc<dyn CallEncoders>) -> Self {
        Self {
            encoder,
            encoders,
            waiting: Vec::new(),
            packets: Vec::new(),
            peaks: Vec::new(),
            meter: Meter::default(),
        }
    }

    /// Encode what is `heard` until its end, telling `recorder` how it goes.
    fn hear_all(&mut self, heard: &Receiver<Heard>, recorder: &Weak<VoiceRecorder>, turn: u64) {
        while let Ok(Heard::Sound(frame)) = heard.recv() {
            let level = self.hear(&frame);
            let Some(recorder) = recorder.upgrade() else {
                return;
            };
            if let Some(level) = level {
                let length = self.length();
                recorder.show(turn, |shown| {
                    if shown.state == RecordingState::Recording {
                        shown.level = level;
                        shown.length = length;
                    }
                });
            }
            if self.packets.len() >= MOST_PACKETS {
                tracing::info!("a voice message reached the longest it can be");
                recorder.stop();
                return;
            }
        }
    }

    fn length(&self) -> Duration {
        self.packets
            .iter()
            .fold(Duration::ZERO, |sum, packet| sum.saturating_add(packet.lasts()))
    }

    /// Encode `frame`; the level when it is due.
    fn hear(&mut self, frame: &AudioFrame) -> Option<u8> {
        let level = self.meter.hear(frame);
        let channels = usize::from(frame.channels.max(1));
        let share = 1.0 / f32::from(frame.channels.max(1));
        let mono: Vec<f32> = frame
            .data
            .chunks_exact(channels)
            .map(|sample| sample.iter().sum::<f32>() * share)
            .collect();
        if frame.sample_rate == RATE {
            self.waiting.extend(mono);
        } else {
            let resampled = self.encoders.resample(&mono, 1, frame.sample_rate, RATE);
            self.waiting.extend(resampled);
        }
        while self.waiting.len() >= PACKET {
            let rest = self.waiting.split_off(PACKET);
            let packet = std::mem::replace(&mut self.waiting, rest);
            self.encode(packet);
        }
        level
    }

    fn encode(&mut self, sound: Vec<f32>) {
        let peak = sound.iter().fold(0.0_f32, |peak, s| peak.max(s.abs()));
        let frame = AudioFrame {
            sample_rate: RATE,
            channels: 1,
            data: sound,
            timestamp_us: 0,
        };
        match self.encoder.encode(&frame) {
            Ok(packet) => {
                self.packets.push(VoicePacket {
                    bytes: packet.into_bytes(),
                    samples: PACKET_SAMPLES,
                });
                self.peaks.push(peak);
            }
            Err(error) => {
                tracing::warn!(error = %error_chain(&error), "20 ms of a voice message lost");
            }
        }
    }

    /// The whole recording; `None` when nothing was heard.
    fn finish(mut self) -> Option<Recorded> {
        if !self.waiting.is_empty() {
            let mut last = std::mem::take(&mut self.waiting);
            last.resize(PACKET, 0.0);
            self.encode(last);
        }
        let length = self.length();
        let loudness = steps(&self.peaks);
        let clip = VoiceClip {
            packets: self.packets.into(),
        };
        (!clip.packets.is_empty()).then(|| Recorded {
            file: ogg_opus::write(&clip),
            length,
            loudness,
        })
    }
}

/// `peaks` in at most [`STEPS`] steps, the loudest of them at the top: a quiet microphone
/// still shows the shape of what was said.
#[allow(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "held between 0 and 1024 first"
)]
fn steps(peaks: &[f32]) -> Vec<u16> {
    let loudest = peaks.iter().copied().fold(0.0, f32::max);
    if loudest <= 0.0 {
        return vec![0; peaks.len().min(STEPS)];
    }
    peaks
        .chunks(peaks.len().div_ceil(STEPS).max(1))
        .map(|part| {
            let peak = part.iter().copied().fold(0.0, f32::max);
            (peak / loudest * LOUDEST).clamp(0.0, LOUDEST) as u16
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shape_is_a_hundred_steps_at_most_with_the_loudest_at_the_top() {
        let mut peaks = vec![0.1; 450];
        peaks.extend([0.2; 5]);
        let steps = steps(&peaks);
        assert_eq!(steps.len(), 91);
        assert_eq!(steps.first(), Some(&512));
        assert_eq!(steps.last(), Some(&1024));
    }

    #[test]
    fn silence_and_a_word_keep_their_own_length() {
        assert_eq!(steps(&[0.0; 300]), vec![0; 100]);
        assert_eq!(steps(&[0.0, 0.5]), [0, 1024]);
        assert!(steps(&[]).is_empty());
    }
}
