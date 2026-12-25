//! Writes down what is said in a voice message (spec 021 M6), with the speech model of the
//! captions.
//!
//! The packets are decoded in the confined child that decodes calls (spec 010), started for
//! the message and gone with it, as is the model.

use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::time::Instant;

use photon_codec::RemoteAudioDecoder;
use photon_codec::RemoteDecoders as _;
use photon_decoder::SandboxedDecoders;
use photon_platform::voice_player::VoiceClip;
use photon_platform::voice_player::VoiceRun;
use photon_platform::voice_writer::TellWords;
use photon_platform::voice_writer::VoiceWords;
use photon_platform::voice_writer::VoiceWriter;
use photon_speech::Heard;
use photon_speech::Listener;
use photon_speech::Thinner;
use photon_types::PlaintextMedia;
use photon_types::WireMedia;

use crate::captions::one_channel;

/// The rate an Opus decoder gives.
const DECODED: u32 = 48_000;
/// Silence after the message, by which the last words come out: 2 s for the model.
const AFTER: usize = 32_000;

/// Writes down voice messages, one at a time, with the model in one folder.
#[derive(Debug, Clone)]
pub struct SpeechWriter {
    dir: PathBuf,
    /// Held by the one that is written.
    turn: Arc<Mutex<()>>,
}

impl SpeechWriter {
    pub(crate) fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            turn: Arc::default(),
        }
    }
}

impl VoiceWriter for SpeechWriter {
    fn write(&self, clip: VoiceClip, tell: TellWords) -> VoiceRun {
        let run = VoiceRun::default();
        let stopped = run.stopped();
        let (writer, told) = (self.clone(), Arc::clone(&tell));
        let spawned = std::thread::Builder::new()
            .name("voice-text".to_owned())
            .spawn(move || {
                let _alone = writer.turn.lock().unwrap_or_else(PoisonError::into_inner);
                let ended = write_out(&writer.dir, &clip, &stopped, &*tell);
                if !stopped() {
                    tell(ended.map_or_else(|reason| VoiceWords::Failed { reason }, VoiceWords::All));
                }
            });
        if let Err(error) = spawned {
            told(VoiceWords::Failed {
                reason: error.to_string(),
            });
        }
        run
    }
}

/// The words of `clip`, telling `tell` as they come, or why there are none. Stopped, it gives
/// what there is.
fn write_out(
    dir: &Path,
    clip: &VoiceClip,
    stopped: &dyn Fn() -> bool,
    tell: &dyn Fn(VoiceWords),
) -> Result<String, String> {
    if stopped() {
        return Ok(String::new());
    }
    let start = Instant::now();
    let mut listener = Listener::new(crate::captions::load(dir)?);
    let mut decoder = SandboxedDecoders::for_files()
        .audio(None)
        .map_err(|error| error.to_string())?;
    let mut words = Words::default();
    let mut hear = |sound: &[f32]| {
        let mut heard = Vec::new();
        let went = listener.hear(sound, &mut heard);
        if words.take(heard) {
            tell(VoiceWords::SoFar(words.all()));
        }
        went.map_err(|error| error.to_string())
    };
    listen(&mut *decoder, clip, stopped, &mut hear)?;
    tracing::info!(took = ?start.elapsed(), message = ?clip.lasts(), "wrote out a voice message");
    Ok(words.all())
}

/// Lets `hear` have the sound of `clip`, at the rate of the model, and a silence after it.
fn listen(
    decoder: &mut dyn RemoteAudioDecoder,
    clip: &VoiceClip,
    stopped: &dyn Fn() -> bool,
    hear: &mut dyn FnMut(&[f32]) -> Result<(), String>,
) -> Result<(), String> {
    let mut thinner = Thinner::from_rate(DECODED).ok_or("no way to the rate of the model")?;
    let mut sounded = false;
    let mut refused = None;
    for packet in clip.packets.iter() {
        if stopped() {
            return Ok(());
        }
        // The core decrypted the file, where it was encrypted, and read these from it.
        let wire = WireMedia::from_network(packet.bytes.clone());
        match decoder.decode(&PlaintextMedia::assume_peer_sends_unencrypted(wire)) {
            Ok(frame) if frame.sample_rate == DECODED => {
                sounded = true;
                hear(&thinner.thin(one_channel(&frame)))?;
            }
            Ok(frame) => return Err(format!("sound of {} samples a second", frame.sample_rate)),
            Err(error) => refused = Some(error),
        }
    }
    match refused {
        Some(error) if !sounded => Err(error.to_string()),
        _ => hear(&vec![0.0; AFTER]),
    }
}

/// The words of one message, put together from what a listener hears.
#[derive(Debug, Default)]
struct Words {
    /// The lines that are done.
    done: String,
    /// The line that still grows.
    going: String,
}

impl Words {
    /// Takes `heard`, and says whether there is anything new.
    fn take(&mut self, heard: Vec<Heard>) -> bool {
        let new = !heard.is_empty();
        for line in heard {
            self.going = line.text;
            if line.ended {
                self.done = self.all();
                self.going.clear();
            }
        }
        new
    }

    fn all(&self) -> String {
        let gap = if self.done.is_empty() || self.going.is_empty() {
            ""
        } else {
            " "
        };
        format!("{}{gap}{}", self.done, self.going)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test that panics is a failing test")]
mod tests {
    use photon_codec::RemoteDecodeError;
    use photon_platform::voice_player::VoicePacket;
    use photon_types::AudioFrame;

    use super::*;

    /// Gives 20 ms of two channels, 0.5 and 0, for each packet, and refuses empty ones.
    struct Half;

    impl RemoteAudioDecoder for Half {
        fn decode(&mut self, packet: &PlaintextMedia) -> Result<AudioFrame, RemoteDecodeError> {
            if packet.as_bytes().is_empty() {
                return Err(RemoteDecodeError::new("refused"));
            }
            Ok(AudioFrame {
                data: [0.5, 0.0].repeat(960),
                sample_rate: DECODED,
                channels: 2,
                timestamp_us: 0,
            })
        }
    }

    fn clip(packets: &[&[u8]]) -> VoiceClip {
        let packet = |bytes: &&[u8]| VoicePacket {
            bytes: bytes.to_vec(),
            samples: 960,
        };
        VoiceClip {
            packets: packets.iter().map(packet).collect(),
        }
    }

    fn heard(clip: &VoiceClip, stopped: bool) -> Result<Vec<f32>, String> {
        let mut all = Vec::new();
        listen(&mut Half, clip, &|| stopped, &mut |sound| {
            all.extend_from_slice(sound);
            Ok(())
        })?;
        Ok(all)
    }

    #[test]
    fn a_message_is_heard_in_one_channel_at_the_models_rate_and_then_silence() {
        let sound = heard(&clip(&[b"1".as_slice(); 10]), false).unwrap();
        // 200 ms, less what the filter still waits for.
        assert!((3_180..=3_200).contains(&(sound.len() - AFTER)), "{}", sound.len());
        let middle = sound.get(1_600).copied().unwrap_or_default();
        assert!((middle - 0.25).abs() < 0.01, "{middle}");
        assert!(sound.iter().rev().take(AFTER).all(|sample| *sample == 0.0));
    }

    #[test]
    fn a_broken_packet_is_passed_over_and_a_broken_message_is_said() {
        assert!(heard(&clip(&[&[1], &[], &[1]]), false).is_ok());
        assert!(heard(&clip(&[&[], &[]]), false).unwrap_err().contains("refused"));
        assert_eq!(heard(&clip(&[&[1]]), true), Ok(Vec::new()));
    }

    #[test]
    fn lines_are_put_together_as_they_grow() {
        let line = |text: &str, ended| Heard {
            text: text.to_owned(),
            ended,
        };
        let mut words = Words::default();
        assert!(!words.take(Vec::new()));
        assert!(words.take(vec![line("So", false), line("So we", false)]));
        assert_eq!(words.all(), "So we");
        words.take(vec![line("So we go.", true)]);
        words.take(vec![line("Then", false)]);
        assert_eq!(words.all(), "So we go. Then");
    }

    #[test]
    fn a_missing_model_is_said() {
        let dir = tempfile::tempdir().unwrap();
        let (said, words) = std::sync::mpsc::channel();
        let writer = SpeechWriter::new(dir.path().join("speech"));
        let _run = writer.write(clip(&[&[1]]), Arc::new(move |news| said.send(news).unwrap()));
        assert!(matches!(words.recv(), Ok(VoiceWords::Failed { .. })));
    }
}
