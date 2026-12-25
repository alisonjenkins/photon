//! Plays voice messages through the speaker.
//!
//! The packets are decoded in the confined child that decodes calls (spec 010), started for
//! the message and gone with it. The sound joins the call's output while one is open, and
//! otherwise opens an output of its own, so nothing keeps the device open once it is over.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::time::Duration;
use std::time::Instant;

use photon_codec::RemoteAudioDecoder;
use photon_codec::RemoteDecodeError;
use photon_codec::RemoteDecoders as _;
use photon_decoder::SandboxedDecoders;
use photon_media::audio_playback::AudioPlayer;
use photon_media::audio_playback::AudioSink;
use photon_media::audio_playback::SharedSink;
use photon_media::audio_playback::shared_sink_progress;
use photon_media::stretch::Stretcher;
use photon_platform::voice_player::HowToPlay;
use photon_platform::voice_player::TellVoice;
use photon_platform::voice_player::VoiceClip;
use photon_platform::voice_player::VoicePlayer;
use photon_platform::voice_player::VoiceProgress;
use photon_platform::voice_player::VoiceRun;
use photon_types::AudioFrame;
use photon_types::PlaintextMedia;
use photon_types::WireMedia;

/// How far ahead of the speaker the sound is handed over: more than the mixer waits for (60
/// ms) and less than it holds (240 ms), also with the longest packet, of 120 ms, on top.
pub(crate) const LEAD: Duration = Duration::from_millis(100);

/// How often it is told how much was heard.
pub(crate) const TELL_EVERY: Duration = Duration::from_millis(200);

/// What a decoder is fed before the place to play from, to sound right there (RFC 7845).
const PREROLL: Duration = Duration::from_millis(80);

/// This many packets refused in a row, and the message is given up.
const MOST_REFUSED: u32 = 25;

type Decoder = Box<dyn RemoteAudioDecoder>;

/// Plays voice messages, one at a time.
#[derive(Clone, Default)]
pub struct SandboxedVoicePlayer {
    /// Held by the one that plays. The next waits for it, as two outputs on one device
    /// disturb each other.
    speaker: Arc<Mutex<()>>,
}

impl SandboxedVoicePlayer {
    /// What whoever else plays on the same speaker has to hold.
    pub(crate) fn speaker(&self) -> Arc<Mutex<()>> {
        Arc::clone(&self.speaker)
    }
}

impl std::fmt::Debug for SandboxedVoicePlayer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SandboxedVoicePlayer").finish_non_exhaustive()
    }
}

impl VoicePlayer for SandboxedVoicePlayer {
    fn play(&self, clip: VoiceClip, how: HowToPlay, tell: TellVoice) -> VoiceRun {
        let run = VoiceRun::default();
        let stopped = run.stopped();
        let speaker = Arc::clone(&self.speaker);
        let told = Arc::clone(&tell);
        let spawned = std::thread::Builder::new()
            .name("voice-message".to_owned())
            .spawn(move || {
                let _alone = speaker.lock().unwrap_or_else(PoisonError::into_inner);
                if stopped() {
                    return;
                }
                let decoder = SandboxedDecoders::for_files().audio(None);
                feed(decoder, &clip, how, &stopped, &*tell, &mut Output::default());
            });
        if let Err(error) = spawned {
            tracing::error!(%error, "could not start the thread that plays a voice message");
            told(VoiceProgress::Failed);
        }
        run
    }
}

/// Where the sound goes, and the time it takes. A trait so that a test can stand in for the
/// speaker.
pub(crate) trait Speaker {
    /// Open the speaker, which can take a while. `false` when there is none.
    fn open(&mut self) -> bool;
    /// Hand over `frame`. `false` when there is no speaker.
    fn play(&mut self, frame: AudioFrame) -> bool;
    /// Wait until `after` has passed since the first call.
    fn wait_until(&mut self, after: Duration);
}

#[derive(Default)]
pub(crate) struct Output {
    own: Option<AudioPlayer>,
    began: Option<Instant>,
}

impl Output {
    fn sink(&mut self) -> Option<AudioSink> {
        // A call's output wins: one of our own would fight it for the device.
        if let SharedSink::Ready(sink) = shared_sink_progress() {
            self.own = None;
            return Some(sink);
        }
        if self.own.is_none() {
            match AudioPlayer::start() {
                Ok(player) => self.own = Some(player),
                Err(error) => {
                    tracing::warn!(%error, "could not open the speaker for a voice message");
                    return None;
                }
            }
        }
        self.own.as_ref().map(AudioPlayer::sink)
    }
}

impl Speaker for Output {
    fn open(&mut self) -> bool {
        self.sink().is_some()
    }

    fn play(&mut self, frame: AudioFrame) -> bool {
        let Some(sink) = self.sink() else {
            return false;
        };
        sink.play("voice-message", frame);
        true
    }

    fn wait_until(&mut self, after: Duration) {
        // The clock starts with the sound, not while the speaker is opened.
        let began = *self.began.get_or_insert_with(Instant::now);
        if let Some(until) = began.checked_add(after) {
            std::thread::sleep(until.saturating_duration_since(Instant::now()));
        }
    }
}

/// Silence as long as `lasts`, which the mixer needs behind a sound shorter than it waits for.
pub(crate) fn silence(lasts: Duration) -> AudioFrame {
    // 96 numbers a millisecond: 48 for each of two channels.
    let numbers = lasts.as_millis().saturating_mul(96);
    AudioFrame {
        sample_rate: 48_000,
        channels: 2,
        data: vec![0.0; usize::try_from(numbers).unwrap_or(0)],
        timestamp_us: 0,
    }
}

/// `frame` as `faster` makes it, where there is one that takes it.
fn sped_up(faster: Option<&mut Stretcher>, frame: AudioFrame) -> AudioFrame {
    match faster {
        Some(faster) if faster.takes(&frame) => AudioFrame {
            data: faster.take(&frame.data),
            ..frame
        },
        _ => frame,
    }
}

/// Play `clip` on `speaker` as `how` says, and `tell` how it goes, until it ends or `stopped`.
fn feed(
    decoder: Result<Decoder, RemoteDecodeError>,
    clip: &VoiceClip,
    how: HowToPlay,
    stopped: &dyn Fn() -> bool,
    tell: &dyn Fn(VoiceProgress),
    speaker: &mut impl Speaker,
) {
    let mut decoder = match decoder {
        Ok(decoder) => decoder,
        Err(error) => {
            tracing::warn!(%error, "no decoder for a voice message");
            return tell(VoiceProgress::Failed);
        }
    };
    let (first, starts) = clip.packet_at(how.from);
    let (warm, _) = clip.packet_at(starts.saturating_sub(PREROLL));
    let speed = how.speed.max(1.0);
    let mut faster = (speed > 1.0).then(|| Stretcher::new(speed, 2));
    // How much of the message was handed over, and how much of that was heard when it was last told.
    let mut handed = Duration::ZERO;
    let mut told = Duration::ZERO;
    let mut refused: u32 = 0;
    let mut sounded = false;
    for (index, packet) in clip.packets.iter().enumerate().skip(warm) {
        if stopped() {
            return;
        }
        // The core decrypted the file, where it was encrypted, and read these from it.
        let wire = WireMedia::from_network(packet.bytes.clone());
        let sound = decoder.decode(&PlaintextMedia::assume_peer_sends_unencrypted(wire));
        if index < first {
            continue;
        }
        let frame = match sound {
            Ok(frame) => {
                refused = 0;
                sounded = true;
                frame
            }
            Err(error) => {
                refused = refused.saturating_add(1);
                if refused >= MOST_REFUSED {
                    tracing::warn!(%error, "a voice message could not be decoded");
                    return tell(VoiceProgress::Failed);
                }
                silence(packet.lasts())
            }
        };
        if !speaker.play(sped_up(faster.as_mut(), frame)) {
            return tell(VoiceProgress::Failed);
        }
        handed = handed.saturating_add(packet.lasts());
        let spent = handed.div_f32(speed).saturating_sub(LEAD);
        speaker.wait_until(spent);
        let heard = spent.mul_f32(speed);
        if heard.saturating_sub(told) >= TELL_EVERY && !stopped() {
            told = heard;
            tell(VoiceProgress::At(starts.saturating_add(heard)));
        }
    }
    if let Some(faster) = &mut faster {
        let data = faster.finish();
        let _ = speaker.play(AudioFrame { data, ..silence(Duration::ZERO) });
    }
    let _ = speaker.play(silence(LEAD));
    speaker.wait_until(handed.div_f32(speed));
    if !stopped() {
        let failed = refused > 0 && !sounded;
        tell(if failed { VoiceProgress::Failed } else { VoiceProgress::Ended });
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use photon_platform::voice_player::VoicePacket;

    use super::*;

    /// Gives each packet's first byte back as its sound, and refuses packets that start with
    /// 255.
    struct Echo;

    impl RemoteAudioDecoder for Echo {
        fn decode(&mut self, packet: &PlaintextMedia) -> Result<AudioFrame, RemoteDecodeError> {
            match packet.as_bytes().first() {
                Some(&first) if first < u8::MAX => Ok(AudioFrame {
                    data: vec![f32::from(first)],
                    ..silence(Duration::ZERO)
                }),
                _ => Err(RemoteDecodeError::new("refused")),
            }
        }
    }

    #[derive(Default)]
    struct Heard {
        /// The first number of each frame.
        frames: Vec<f32>,
        waited: Duration,
        missing: bool,
    }

    impl Speaker for Heard {
        fn open(&mut self) -> bool {
            !self.missing
        }

        fn play(&mut self, frame: AudioFrame) -> bool {
            self.frames.extend(frame.data.first());
            !self.missing
        }

        fn wait_until(&mut self, after: Duration) {
            self.waited = after;
        }
    }

    /// A message of 20 ms packets that start with `firsts`.
    fn clip(firsts: impl IntoIterator<Item = u8>) -> VoiceClip {
        let packet = |first| VoicePacket {
            bytes: vec![first],
            samples: 960,
        };
        VoiceClip {
            packets: firsts.into_iter().map(packet).collect(),
        }
    }

    /// Play `clip` from `from` and return what was heard and told.
    fn played(clip: &VoiceClip, from: u64, heard: Heard) -> (Heard, Vec<VoiceProgress>) {
        let from = ms(from);
        played_as(clip, HowToPlay { from, speed: 1.0 }, heard)
    }

    fn played_as(
        clip: &VoiceClip,
        how: HowToPlay,
        mut heard: Heard,
    ) -> (Heard, Vec<VoiceProgress>) {
        let told = RefCell::new(Vec::new());
        feed(
            Ok(Box::new(Echo)),
            clip,
            how,
            &|| false,
            &|progress| told.borrow_mut().push(progress),
            &mut heard,
        );
        (heard, told.into_inner())
    }

    const fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    #[test]
    fn it_tells_how_far_it_is_and_ends_when_all_was_heard() {
        let (heard, told) = played(&clip([1; 30]), 0, Heard::default());
        let expected = [
            VoiceProgress::At(ms(200)),
            VoiceProgress::At(ms(400)),
            VoiceProgress::Ended,
        ];
        assert_eq!(told, expected);
        assert_eq!(heard.waited, ms(600));
        // The message, and the silence behind it.
        assert_eq!(heard.frames.len(), 31);
    }

    #[test]
    fn at_twice_the_speed_it_takes_half_the_time_and_tells_its_own() {
        let how = HowToPlay {
            from: ms(0),
            speed: 2.0,
        };
        let (heard, told) = played_as(&clip([1; 60]), how, Heard::default());
        assert_eq!(heard.waited, ms(600));
        assert_eq!(told.first(), Some(&VoiceProgress::At(ms(200))));
        assert_eq!(told.last(), Some(&VoiceProgress::Ended));
        let last = told.iter().rev().nth(1);
        assert!(matches!(last, Some(VoiceProgress::At(at)) if *at >= ms(900)), "{last:?}");
    }

    #[test]
    fn it_starts_in_the_middle_without_what_only_warms_the_decoder() {
        let (heard, told) = played(&clip(0..40), 330, Heard::default());
        assert_eq!(heard.frames.first(), Some(&16.0));
        assert_eq!(told.first(), Some(&VoiceProgress::At(ms(520))));
        let (heard, told) = played(&clip(0..30), 9_000, Heard::default());
        assert_eq!((heard.frames.len(), told), (1, vec![VoiceProgress::Ended]));
    }

    #[test]
    fn a_broken_packet_is_a_gap_and_a_broken_message_fails() {
        let (heard, told) = played(&clip([1, 255, 3]), 0, Heard::default());
        assert_eq!(heard.frames, [1.0, 0.0, 3.0, 0.0]);
        assert_eq!(told, [VoiceProgress::Ended]);
        for refused in [3, 100] {
            let (_, told) = played(&clip(vec![255; refused]), 0, Heard::default());
            assert_eq!(told.last(), Some(&VoiceProgress::Failed));
        }
    }

    #[test]
    fn without_a_speaker_it_fails() {
        let heard = Heard {
            missing: true,
            ..Heard::default()
        };
        assert_eq!(played(&clip([1, 2]), 0, heard).1, [VoiceProgress::Failed]);
    }

    #[test]
    fn nothing_is_told_once_it_was_stopped() {
        let told = RefCell::new(0);
        let tell = |_| *told.borrow_mut() += 1;
        let mut heard = Heard::default();
        let stopped = || true;
        let clip = clip([1; 60]);
        let how = HowToPlay { from: ms(0), speed: 1.0 };
        feed(Ok(Box::new(Echo)), &clip, how, &stopped, &tell, &mut heard);
        assert_eq!((told.into_inner(), heard.frames.len()), (0, 0));
    }
}
