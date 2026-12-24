//! Notices someone talking to a call that does not hear them.
//!
//! Muting closes the microphone, so this opens it again to listen. That is only done for
//! people who asked for it: the desktop shows the microphone in use while they are muted.
//! What it hears is measured and dropped, frame by frame.

#[cfg(target_arch = "wasm32")]
use std::rc::Rc as Shared;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc as Shared;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use photon_platform::capture::AudioFrameSink;
use photon_types::AudioFrame;

/// Loudness from which a frame counts as talking: -38 dB below full scale. Speech at a desk
/// is some 10 dB over it, and a quiet room 10 dB or more under it.
const TALKING_RMS: f32 = 0.0126;
/// How much of the time between two readings has to be talking. A key press or a click is
/// loud for a frame or two only.
const ENOUGH: Duration = Duration::from_millis(300);
/// For how many readings the warning stays after the last talking.
const STAYS: u8 = 3;

/// Whether people who asked for it are told that they talk while muted. The Calls page sets
/// it, and each call follows it.
#[derive(Debug, Default)]
pub struct OverhearChoice(AtomicBool);

impl OverhearChoice {
    pub fn set(&self, on: bool) {
        self.0.store(on, Ordering::Relaxed);
    }

    #[must_use]
    pub fn is_on(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// How long the open microphone heard talking since the last reading.
#[derive(Debug, Clone, Default)]
pub struct Overheard {
    talking: Arc<Mutex<Duration>>,
    /// Readings left for which the warning stays.
    left: u8,
}

impl Overheard {
    /// Where a microphone opened to listen puts its frames.
    #[must_use]
    pub fn sink(&self) -> AudioFrameSink {
        let talking = Arc::clone(&self.talking);
        Shared::new(move |frame: AudioFrame| {
            if is_talking(&frame) {
                let mut heard = talking.lock().unwrap_or_else(PoisonError::into_inner);
                *heard = heard.saturating_add(lasting(&frame));
            }
        })
    }

    /// Read what was heard since the last reading: whether to warn now. With `others_talking`
    /// it may be them, out of the speakers, so it counts for nothing.
    pub fn read(&mut self, others_talking: bool) -> bool {
        let heard = std::mem::take(
            &mut *self.talking.lock().unwrap_or_else(PoisonError::into_inner),
        );
        self.left = if heard >= ENOUGH && !others_talking {
            STAYS
        } else {
            self.left.saturating_sub(1)
        };
        self.left > 0
    }
}

fn is_talking(frame: &AudioFrame) -> bool {
    let (squares, samples) = frame
        .data
        .iter()
        .fold((0.0_f32, 0.0_f32), |(squares, samples), sample| {
            (sample.mul_add(*sample, squares), samples + 1.0)
        });
    samples > 0.0 && (squares / samples).sqrt() >= TALKING_RMS
}

fn lasting(frame: &AudioFrame) -> Duration {
    let a_second = u64::from(frame.sample_rate).saturating_mul(u64::from(frame.channels));
    let samples = u64::try_from(frame.data.len()).unwrap_or(u64::MAX);
    let micros = samples.saturating_mul(1_000_000).checked_div(a_second);
    Duration::from_micros(micros.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `count` stereo frames of 10 ms at `level`.
    fn hear(overheard: &Overheard, level: f32, count: usize) {
        let sink = overheard.sink();
        for _ in 0..count {
            sink(AudioFrame {
                sample_rate: 48_000,
                channels: 2,
                data: vec![level; 960],
                timestamp_us: 0,
            });
        }
    }

    #[test]
    fn talking_warns_and_the_warning_stays_a_little_after_it() {
        let mut overheard = Overheard::default();
        assert!(!overheard.read(false));
        hear(&overheard, 0.05, 30);
        assert!(overheard.read(false));
        assert!(overheard.read(false));
        assert!(overheard.read(false));
        assert!(!overheard.read(false));
    }

    #[test]
    fn a_quiet_room_and_a_key_press_do_not_warn() {
        let mut overheard = Overheard::default();
        hear(&overheard, 0.004, 100);
        assert!(!overheard.read(false));
        hear(&overheard, 0.5, 29);
        assert!(!overheard.read(false));
        hear(&overheard, 0.5, 29);
        assert!(!overheard.read(false), "each reading starts anew");
    }

    #[test]
    fn the_others_out_of_the_speakers_do_not_warn() {
        let mut overheard = Overheard::default();
        hear(&overheard, 0.5, 100);
        assert!(!overheard.read(true));
        assert!(!overheard.read(false), "what was heard then is forgotten");
    }

    #[test]
    fn an_empty_or_broken_frame_is_nothing() {
        let frame = |sample_rate, data| AudioFrame {
            sample_rate,
            channels: 1,
            data,
            timestamp_us: 0,
        };
        assert!(!is_talking(&frame(48_000, Vec::new())));
        assert_eq!(lasting(&frame(0, vec![1.0; 10])), Duration::ZERO);
        assert_eq!(lasting(&frame(1_000, vec![1.0; 10])), Duration::from_millis(10));
    }
}
