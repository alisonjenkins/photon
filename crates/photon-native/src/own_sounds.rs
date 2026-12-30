//! The user's own sounds: asks for a sound file and reads its start.
//!
//! Reading is on a thread of its own, which ends with the answer. The decoders are pure Rust
//! and forbid unsafe code.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::Duration;

use photon_core::sounds::own::{OnChosen, OnLoaded, SoundFileError, SoundFiles, longest};
use photon_core::sounds::{SoundId, synth};
use photon_media::audio_playback::resample_interleaved;
use photon_platform::sound::SoundClip;
use photon_platform::voice::STAGE_RATE;
#[cfg(target_os = "linux")]
use photon_text::tr;
use symphonia::core::audio::GenericAudioBufferRef;
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;

use crate::sounds::SoundPlayer;

/// A file cut at [`longest`] fades out over this, so it does not click.
const FADE: Duration = Duration::from_millis(100);
/// Sample rates past this are no sound file anyone made.
const HIGHEST_RATE: u32 = 384_000;

/// Reads sound files into a [`SoundPlayer`].
#[derive(Debug, Clone)]
pub struct NativeSoundFiles {
    player: SoundPlayer,
}

impl NativeSoundFiles {
    /// Files chosen here play from `player` and its copies.
    #[must_use]
    pub const fn new(player: SoundPlayer) -> Self {
        Self { player }
    }
}

impl SoundFiles for NativeSoundFiles {
    fn choose(&self, chosen: OnChosen) {
        on_a_thread(move || chosen(ask()));
    }

    fn load(&self, sound: SoundId, file: PathBuf, loaded: OnLoaded) {
        let player = self.player.clone();
        on_a_thread(move || {
            loaded(read(&file, sound).inspect(|clip| player.use_clip(sound, clip.clone())));
        });
    }

    fn use_built_in(&self, sound: SoundId) {
        self.player.use_clip(sound, synth::clip(sound));
    }
}

fn on_a_thread(work: impl FnOnce() + Send + 'static) {
    let spawned = std::thread::Builder::new()
        .name("own-sounds".to_owned())
        .spawn(work);
    if let Err(error) = spawned {
        tracing::warn!(%error, "could not start the sound file thread");
    }
}

#[cfg(target_os = "linux")]
fn ask() -> Result<Option<PathBuf>, SoundFileError> {
    use ashpd::desktop::file_chooser::FileFilter;

    let kinds = FileFilter::new(tr!("Sounds"))
        .mimetype("audio/x-wav")
        .mimetype("audio/ogg")
        .mimetype("audio/mpeg")
        .mimetype("audio/flac");
    let file = crate::files::ask_for_file(tr!("Choose a sound"), "Choose", Some(kinds));
    futures_lite::future::block_on(file).map_err(|error| {
        tracing::warn!(%error, "could not ask for a sound file");
        SoundFileError::NoChooser
    })
}

/// This target has no file chooser.
#[cfg(not(target_os = "linux"))]
const fn ask() -> Result<Option<PathBuf>, SoundFileError> {
    Err(SoundFileError::NoChooser)
}

/// The first [`longest`] of `file`, as one channel and no louder than the built-in sounds. One
/// for the soundboard is at the rate a call sends.
fn read(file: &Path, sound: SoundId) -> Result<SoundClip, SoundFileError> {
    let unreadable = |error: std::io::Error| {
        tracing::warn!(%error, "could not read a sound file");
        SoundFileError::Unreadable
    };
    // Opening a pipe would wait for its other end.
    if !std::fs::metadata(file).map_err(unreadable)?.is_file() {
        return Err(SoundFileError::Unreadable);
    }
    let source = File::open(file).map_err(unreadable)?;
    let mut hint = Hint::new();
    if let Some(kind) = file.extension().and_then(|kind| kind.to_str()) {
        hint.with_extension(kind);
    }
    let clip = decode(source, &hint, longest(sound)).map_err(|error| {
        tracing::info!(%error, "not a sound Photon can play");
        SoundFileError::NotASound
    })?;
    Ok(match sound {
        SoundId::Board(_) => at_stage_rate(clip),
        _ => clip,
    })
}

fn at_stage_rate(clip: SoundClip) -> SoundClip {
    if clip.sample_rate == STAGE_RATE {
        return clip;
    }
    SoundClip {
        sample_rate: STAGE_RATE,
        samples: resample_interleaved(&clip.samples, 1, clip.sample_rate, STAGE_RATE).into(),
    }
}

fn decode(source: File, hint: &Hint, longest: Duration) -> Result<SoundClip, Error> {
    let stream = MediaSourceStream::new(Box::new(source), MediaSourceStreamOptions::default());
    let mut format = symphonia::default::get_probe().probe(
        hint,
        stream,
        FormatOptions::default(),
        MetadataOptions::default(),
    )?;
    let none = Error::Unsupported("no audio in the file");
    let Some(track) = format.default_track(TrackType::Audio) else {
        return Err(none);
    };
    let Some(codec) = track.codec_params.as_ref().and_then(|codec| codec.audio()) else {
        return Err(none);
    };
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(codec, &AudioDecoderOptions::default())?;
    let track = track.id;

    let mut sound = Sound {
        longest,
        ..Sound::default()
    };
    while !sound.is_full() {
        // What was read before a file breaks off is still a sound.
        let Ok(Some(packet)) = format.next_packet() else {
            break;
        };
        if packet.track_id != track {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(audio) => {
                if !sound.add(&audio) {
                    break;
                }
            }
            // One broken packet; the next may be whole.
            Err(Error::DecodeError(_) | Error::IoError(_)) => {}
            Err(_) => break,
        }
    }
    sound.finish().ok_or(none)
}

/// The sound read so far, as one channel.
#[derive(Default)]
struct Sound {
    /// How much of the file is wanted.
    longest: Duration,
    rate: u32,
    samples: Vec<f32>,
    /// One packet, its channels in turn.
    packet: Vec<f32>,
}

impl Sound {
    /// Add what `audio` holds. False when it does not go on from what came before.
    fn add(&mut self, audio: &GenericAudioBufferRef<'_>) -> bool {
        let (rate, channels) = (audio.spec().rate(), audio.num_planes());
        if self.rate == 0 && (1..=HIGHEST_RATE).contains(&rate) {
            self.rate = rate;
        }
        if rate != self.rate || channels == 0 {
            return false;
        }
        audio.copy_to_vec_interleaved(&mut self.packet);
        #[expect(
            clippy::cast_precision_loss,
            clippy::as_conversions,
            reason = "a file has a handful of channels"
        )]
        let share = 1.0 / channels as f32;
        self.samples
            .extend(self.packet.chunks_exact(channels).map(|frame| {
                let mixed = frame.iter().sum::<f32>() * share;
                if mixed.is_finite() { mixed } else { 0.0 }
            }));
        true
    }

    fn frames(&self, of: Duration) -> usize {
        let frames = u128::from(self.rate).saturating_mul(of.as_millis()) / 1000;
        usize::try_from(frames).unwrap_or(usize::MAX)
    }

    fn is_full(&self) -> bool {
        self.rate != 0 && self.samples.len() > self.frames(self.longest)
    }

    /// `None` when there is nothing to hear.
    fn finish(mut self) -> Option<SoundClip> {
        if self.is_full() {
            self.samples.truncate(self.frames(self.longest));
            let fade = self.frames(FADE).max(1);
            #[expect(
                clippy::cast_precision_loss,
                clippy::as_conversions,
                reason = "far fewer frames than an f32 counts exactly"
            )]
            for (left, sample) in self.samples.iter_mut().rev().take(fade).enumerate() {
                *sample *= left as f32 / fade as f32;
            }
        }
        let peak = self
            .samples
            .iter()
            .fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
        if peak <= f32::EPSILON {
            return None;
        }
        let gain = (synth::PEAK / peak).min(1.0);
        Some(SoundClip {
            sample_rate: self.rate,
            samples: self.samples.iter().map(|sample| sample * gain).collect(),
        })
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::arithmetic_side_effects)]
mod tests {
    use std::sync::{Arc, Mutex, mpsc};

    use photon_api::sounds::{BoardSound, OwnSlot};
    use photon_platform::sound::{SoundError, SoundOutput};

    use super::*;

    fn sample(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/sounds")
            .join(name)
    }

    /// A WAV file of 32-bit floats at 8 kHz with `samples`, its two channels in turn.
    fn wav(dir: &Path, samples: &[f32]) -> PathBuf {
        let data: Vec<u8> = samples
            .iter()
            .flat_map(|sample| sample.to_le_bytes())
            .collect();
        let size = u32::try_from(data.len()).expect("a small file");
        let mut file = Vec::new();
        file.extend(b"RIFF");
        file.extend((size + 36).to_le_bytes());
        file.extend(b"WAVEfmt ");
        file.extend(16_u32.to_le_bytes());
        // Floats, in two channels.
        file.extend(3_u16.to_le_bytes());
        file.extend(2_u16.to_le_bytes());
        file.extend(8_000_u32.to_le_bytes());
        file.extend(64_000_u32.to_le_bytes());
        file.extend(8_u16.to_le_bytes());
        file.extend(32_u16.to_le_bytes());
        file.extend(b"data");
        file.extend(size.to_le_bytes());
        file.extend(data);
        let path = dir.join("sound.wav");
        std::fs::write(&path, file).expect("written");
        path
    }

    fn peak(clip: &SoundClip) -> f32 {
        clip.samples
            .iter()
            .fold(0.0, |peak, sample| peak.max(sample.abs()))
    }

    #[test]
    fn each_kind_of_file_is_read() {
        for name in ["tone.ogg", "tone.mp3", "tone.flac"] {
            let clip = read(&sample(name), SoundId::Ring).expect(name);
            assert_eq!(clip.sample_rate, 44_100, "{name}");
            let millis = clip.duration().as_millis();
            assert!((290..=360).contains(&millis), "{name} is {millis} ms");
            assert!(peak(&clip) > 0.05, "{name} is heard");
        }
    }

    #[test]
    fn channels_are_mixed_and_a_loud_file_is_no_louder_than_the_built_in_sounds() {
        let dir = tempfile::tempdir().expect("a folder");
        let clip = read(&wav(dir.path(), &[1.0, 1.0, 1.0, 0.0, f32::NAN, 0.0]), SoundId::Ring).expect("read");
        assert_eq!(*clip.samples, [synth::PEAK, synth::PEAK / 2.0, 0.0]);
        let quiet = read(&wav(dir.path(), &[0.25, 0.25]), SoundId::Ring).expect("read");
        assert_eq!(*quiet.samples, [0.25]);
    }

    #[test]
    fn a_long_file_is_cut_where_the_next_ring_starts_and_fades_out() {
        assert_eq!(longest(SoundId::Ring), photon_core::ringing::RING_EVERY);
        let dir = tempfile::tempdir().expect("a folder");
        let clip = read(&wav(dir.path(), &vec![0.4; 2 * 8_000 * 5]), SoundId::Ring).expect("read");
        assert_eq!(clip.duration(), longest(SoundId::Ring));
        assert_eq!(clip.samples.last(), Some(&0.0));
        assert_eq!(clip.samples.first(), Some(&0.4));
    }

    #[test]
    fn a_soundboard_file_may_be_longer_and_comes_at_the_rate_a_call_sends() {
        let board = SoundId::Board(BoardSound::Own(OwnSlot::First));
        let dir = tempfile::tempdir().expect("a folder");
        let clip = read(&wav(dir.path(), &vec![0.4; 2 * 8_000 * 12]), board).expect("read");
        assert_eq!(clip.sample_rate, STAGE_RATE);
        assert_eq!(clip.duration(), Duration::from_secs(10));
        assert!((peak(&clip) - 0.4).abs() < 1e-6);
        let flac = read(&sample("tone.flac"), board).expect("read");
        assert_eq!(flac.sample_rate, STAGE_RATE);
        assert!((290..=360).contains(&flac.duration().as_millis()));
    }

    #[test]
    fn what_is_no_sound_is_refused() {
        let dir = tempfile::tempdir().expect("a folder");
        let text = dir.path().join("notes.ogg");
        std::fs::write(&text, "not a sound, whatever its name").expect("written");
        let silent = wav(dir.path(), &[0.0; 64]);
        for file in [text, silent, sample("tone.opus")] {
            assert_eq!(read(&file, SoundId::Ring), Err(SoundFileError::NotASound), "{file:?}");
        }
        for file in [dir.path().join("gone.wav"), dir.path().to_owned()] {
            assert_eq!(read(&file, SoundId::Ring), Err(SoundFileError::Unreadable), "{file:?}");
        }
    }

    #[derive(Default)]
    struct Speaker(Mutex<Vec<SoundClip>>);

    impl SoundOutput for Speaker {
        fn play(&self, clip: SoundClip, _: f32) -> Result<(), SoundError> {
            self.0.lock().expect("the clips").push(clip);
            Ok(())
        }
    }

    #[test]
    fn a_loaded_file_plays_until_the_built_in_sound_is_back() {
        let speaker = Arc::new(Speaker::default());
        let player = SoundPlayer::new(speaker.clone());
        let files = NativeSoundFiles::new(player.clone());
        let (answer, answers) = mpsc::channel();
        let load = |name: &str| {
            let answer = answer.clone();
            let loaded = move |loaded| answer.send(loaded).expect("the test waits");
            files.load(SoundId::Ring, sample(name), Box::new(loaded));
            answers.recv().expect("an answer")
        };
        let play = || {
            player.play(SoundId::Ring, 100);
            speaker.0.lock().expect("the clips").pop()
        };
        let loaded = load("tone.flac");
        let own = read(&sample("tone.flac"), SoundId::Ring).ok();
        assert_eq!(loaded.ok(), own);
        assert_eq!(play(), own);
        // One that can't be read leaves the last in place.
        assert_eq!(load("gone.flac"), Err(SoundFileError::Unreadable));
        assert_eq!(play(), own);
        files.use_built_in(SoundId::Ring);
        assert_eq!(play(), Some(synth::clip(SoundId::Ring)));
    }
}
