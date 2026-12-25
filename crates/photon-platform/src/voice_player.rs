//! Playing a voice message someone sent.
//!
//! The core reads the file's container itself and hands over the Opus packets. A player
//! decodes them where a fault in the decoder cannot reach the account (spec 010), and plays
//! them on the speaker the user chose.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::time::Duration;

/// Opus counts in samples of 48 kHz, whatever rate was recorded.
const SAMPLES_PER_SECOND: u64 = 48_000;

/// How long `samples` of 48 kHz last.
#[must_use]
pub const fn samples_last(samples: u64) -> Duration {
    Duration::from_micros(samples.saturating_mul(1_000_000) / SAMPLES_PER_SECOND)
}

/// One Opus packet of a voice message, as it was sent: not decoded, and not to be trusted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoicePacket {
    pub bytes: Vec<u8>,
    /// How many samples of 48 kHz its header says it holds.
    pub samples: u32,
}

impl VoicePacket {
    /// How long it plays.
    #[must_use]
    pub fn lasts(&self) -> Duration {
        samples_last(u64::from(self.samples))
    }
}

/// A voice message, ready to be decoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceClip {
    pub packets: Arc<[VoicePacket]>,
}

impl VoiceClip {
    /// How long the whole message plays.
    #[must_use]
    pub fn lasts(&self) -> Duration {
        self.packets
            .iter()
            .fold(Duration::ZERO, |sum, packet| sum.saturating_add(packet.lasts()))
    }

    /// The first packet to play from `at`, and where that packet starts.
    #[must_use]
    pub fn packet_at(&self, at: Duration) -> (usize, Duration) {
        let mut start = Duration::ZERO;
        for (index, packet) in self.packets.iter().enumerate() {
            let end = start.saturating_add(packet.lasts());
            if end > at {
                return (index, start);
            }
            start = end;
        }
        (self.packets.len(), start)
    }
}

/// What a player says while it plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceProgress {
    /// This much of the message has been heard.
    At(Duration),
    /// It was heard to its end.
    Ended,
    /// It could not be decoded, or there is no speaker.
    Failed,
}

/// Where a player says how it goes. Called from a thread of the player's own.
pub type TellVoice = Arc<dyn Fn(VoiceProgress) + Send + Sync>;

/// Playing under way. Dropping it stops the sound, and nothing is told after that.
#[derive(Debug, Default)]
pub struct VoiceRun(Arc<AtomicBool>);

impl VoiceRun {
    /// Says whether this was dropped, for the player's thread.
    pub fn stopped(&self) -> impl Fn() -> bool + Send + 'static {
        let stopped = Arc::clone(&self.0);
        move || stopped.load(Ordering::Acquire)
    }
}

impl Drop for VoiceRun {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

/// How a voice message is played.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HowToPlay {
    /// It begins this far into the message.
    pub from: Duration,
    /// It goes this many times as fast as it was spoken, at the same pitch.
    pub speed: f32,
}

/// Plays voice messages.
pub trait VoicePlayer: Send + Sync {
    /// Play `clip` as `how` says, and `tell` how it goes. Returns at once.
    fn play(&self, clip: VoiceClip, how: HowToPlay, tell: TellVoice) -> VoiceRun;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(samples: &[u32]) -> VoiceClip {
        VoiceClip {
            packets: samples
                .iter()
                .map(|&samples| VoicePacket {
                    bytes: Vec::new(),
                    samples,
                })
                .collect(),
        }
    }

    #[test]
    fn a_clip_lasts_as_long_as_its_packets() {
        assert_eq!(clip(&[960, 960, 2880]).lasts(), Duration::from_millis(100));
        assert_eq!(clip(&[]).lasts(), Duration::ZERO);
    }

    #[test]
    fn a_place_in_it_falls_in_a_packet_or_past_the_last() {
        let clip = clip(&[960, 2880, 960]);
        let ms = Duration::from_millis;
        assert_eq!(clip.packet_at(ms(0)), (0, ms(0)));
        assert_eq!(clip.packet_at(ms(20)), (1, ms(20)));
        assert_eq!(clip.packet_at(ms(79)), (1, ms(20)));
        assert_eq!(clip.packet_at(ms(500)), (3, ms(100)));
    }

    #[test]
    fn dropping_a_run_stops_it() {
        let run = VoiceRun::default();
        let stopped = run.stopped();
        assert!(!stopped());
        drop(run);
        assert!(stopped());
    }
}
