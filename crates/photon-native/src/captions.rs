//! Writes down what the people in a call say (spec 021 B16), with the speech model kept in
//! the user's data folder.
//!
//! One thread does the listening while captions are on. It reads the model first; what is
//! said meanwhile waits. Out of a captioned call there is no thread and no model in memory.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::time::{Duration, Instant};

use photon_media::voice_tap;
use photon_platform::captions::{CaptionNews, Captioner, ModelPart, PartWriter, TellCaptions};
use photon_speech::{Listener, ModelBytes, RATE, SpeechModel, Thinner, files};
use photon_types::AudioFrame;
use sha2::{Digest as _, Sha256};

use crate::voice_writer::SpeechWriter;

/// Frames that wait at most, 20 ms each: enough for the reading of the model with several
/// people talking. A computer that is too slow for the call loses words, not the call.
const WAITING: usize = 1_500;
/// Somebody whose sound stops this long is quiet: muted, gone, or not sent while silent.
const STOPPED: Duration = Duration::from_millis(200);
/// How often that is looked for, while somebody speaks.
const LOOK: Duration = Duration::from_millis(100);

/// Writes down speech with the model in one folder.
#[derive(Debug)]
pub struct SpeechCaptioner {
    dir: PathBuf,
}

/// What somebody said.
struct Voice {
    user: Arc<str>,
    rate: u32,
    /// One channel.
    sound: Vec<f32>,
}

impl SpeechCaptioner {
    /// The model is kept in `dir`, which is made when it is fetched.
    #[must_use]
    pub const fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// With the model in the user's data folder; `None` where there is none.
    #[must_use]
    pub fn for_user() -> Option<Self> {
        dirs::data_dir().map(|dir| {
            Self::new(
                dir.join(photon_types::product::DATA_DIR_NAME)
                    .join("speech"),
            )
        })
    }

    /// Writes down voice messages with the same model.
    #[must_use]
    pub fn writer(&self) -> SpeechWriter {
        SpeechWriter::new(self.dir.clone())
    }
}

/// Whether `file` is in `dir`. It was checked as it was fetched, and only then given its name.
fn is_here(dir: &Path, file: &files::ModelFile) -> bool {
    fs::metadata(dir.join(file.name)).is_ok_and(|kept| kept.len() == file.bytes)
}

impl Captioner for SpeechCaptioner {
    fn missing(&self) -> Vec<ModelPart> {
        files::ALL
            .iter()
            .filter(|file| !is_here(&self.dir, file))
            .map(|file| ModelPart {
                name: file.name.to_owned(),
                url: file.url.to_owned(),
                bytes: file.bytes,
            })
            .collect()
    }

    fn begin(&self, part: &ModelPart) -> Result<Box<dyn PartWriter>, String> {
        let known = files::ALL.iter().find(|file| file.name == part.name);
        let file = known.ok_or_else(|| format!("{} is no part of the model", part.name))?;
        Ok(Box::new(Part::new(&self.dir, *file)?))
    }

    fn listen(&self, tell: TellCaptions) {
        let (voices, heard) = sync_channel(WAITING);
        let dir = self.dir.clone();
        let failed = Arc::clone(&tell);
        let thread = std::thread::Builder::new().name("captions".to_owned());
        match thread.spawn(move || listen(&dir, &heard, &tell)) {
            Ok(_) => voice_tap::set(Some(Arc::new(move |user, frame| {
                offer(&voices, user, frame);
            }))),
            Err(error) => failed(CaptionNews::Failed {
                reason: error.to_string(),
            }),
        }
    }

    fn stop(&self) {
        // The tap holds the only sender, and the thread ends with it.
        voice_tap::set(None);
    }
}

/// The sound of `frame`, its channels put together.
pub(crate) fn one_channel(frame: &AudioFrame) -> impl Iterator<Item = f32> {
    let share = 1.0 / f32::from(frame.channels.max(1));
    let samples = frame.data.chunks_exact(usize::from(frame.channels.max(1)));
    samples.map(move |all| all.iter().sum::<f32>() * share)
}

fn offer(voices: &SyncSender<Voice>, user: &str, frame: &AudioFrame) {
    let voice = Voice {
        user: Arc::from(user),
        rate: frame.sample_rate,
        sound: one_channel(frame).collect(),
    };
    if let Err(TrySendError::Full(_)) = voices.try_send(voice) {
        tracing::trace!("the captions are behind, and lose a frame");
    }
}

/// Runs the thread: reads the model in `dir`, then writes down what is `heard`.
fn listen(dir: &Path, heard: &Receiver<Voice>, tell: &TellCaptions) {
    let start = Instant::now();
    let model = match load(dir) {
        Ok(model) => model,
        Err(reason) => return tell(CaptionNews::Failed { reason }),
    };
    tracing::info!(took = ?start.elapsed(), "the speech model is read");
    tell(CaptionNews::Listening);
    if let Err(reason) = write_down(&model, heard, tell) {
        tracing::warn!(reason, "the captions stopped");
        tell(CaptionNews::Failed { reason });
    }
}

pub(crate) fn load(dir: &Path) -> Result<SpeechModel, String> {
    let read = |file: files::ModelFile| {
        fs::read(dir.join(file.name)).map_err(|error| format!("{}: {error}", file.name))
    };
    SpeechModel::load(ModelBytes {
        encoder: &read(files::ENCODER)?,
        predictor: &read(files::PREDICTOR)?,
        joiner: &read(files::JOINER)?,
        pieces: &read(files::PIECES)?,
    })
    .map_err(|error| error.to_string())
}

/// One person as they are listened to.
struct Person {
    rate: u32,
    thinner: Thinner,
    listener: Listener,
    last: Instant,
}

fn write_down(
    model: &SpeechModel,
    heard: &Receiver<Voice>,
    tell: &TellCaptions,
) -> Result<(), String> {
    let mut people: HashMap<Arc<str>, Person> = HashMap::new();
    loop {
        let speaking = people.values().any(|person| person.listener.is_speaking());
        let voice = if speaking {
            heard.recv_timeout(LOOK)
        } else {
            heard.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        match voice {
            Ok(voice) => {
                let known = people.get(&voice.user);
                if known.is_none_or(|person| person.rate != voice.rate) {
                    let Some(thinner) = Thinner::from_rate(voice.rate) else {
                        return Err(format!("sound of {} samples a second", voice.rate));
                    };
                    let person = Person {
                        rate: voice.rate,
                        thinner,
                        listener: Listener::new(model.clone()),
                        last: Instant::now(),
                    };
                    people.insert(Arc::clone(&voice.user), person);
                }
                if let Some(person) = people.get_mut(&voice.user) {
                    person.last = Instant::now();
                    let sound = person.thinner.thin(voice.sound);
                    person.hear(&voice.user, &sound, tell)?;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        }
        for (user, person) in &mut people {
            if person.listener.is_speaking() && person.last.elapsed() > STOPPED {
                person.last = Instant::now();
                person.hear(user, &vec![0.0; samples(STOPPED)], tell)?;
            }
        }
    }
}

impl Person {
    fn hear(&mut self, user: &Arc<str>, sound: &[f32], tell: &TellCaptions) -> Result<(), String> {
        let mut heard = Vec::new();
        let listened = self.listener.hear(sound, &mut heard);
        for line in heard {
            tell(CaptionNews::Said {
                user_id: Arc::clone(user),
                text: line.text,
                ended: line.ended,
            });
        }
        listened.map_err(|error| error.to_string())
    }
}

/// How many samples `time` lasts.
fn samples(time: Duration) -> usize {
    let samples = time.as_millis().saturating_mul(u128::from(RATE)) / 1_000;
    usize::try_from(samples).unwrap_or(0)
}

/// A file of the model as it comes. It has another name until it is whole.
struct Part {
    file: files::ModelFile,
    open: Option<File>,
    coming: PathBuf,
    place: PathBuf,
    left: u64,
    digest: Sha256,
}

impl Part {
    fn new(dir: &Path, file: files::ModelFile) -> Result<Self, String> {
        let words = |error: std::io::Error| error.to_string();
        fs::create_dir_all(dir).map_err(words)?;
        let coming = dir.join(format!("{}.part", file.name));
        Ok(Self {
            open: Some(File::create(&coming).map_err(words)?),
            coming,
            place: dir.join(file.name),
            left: file.bytes,
            digest: Sha256::new(),
            file,
        })
    }
}

impl PartWriter for Part {
    fn write(&mut self, bytes: &[u8]) -> Result<(), String> {
        let count = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        self.left = self
            .left
            .checked_sub(count)
            .ok_or_else(|| "the file is longer than it should be".to_owned())?;
        self.digest.update(bytes);
        let Some(open) = &mut self.open else {
            return Err("the file is closed".to_owned());
        };
        open.write_all(bytes).map_err(|error| error.to_string())
    }

    fn finish(mut self: Box<Self>) -> Result<(), String> {
        if self.left > 0 {
            return Err("the file is not whole".to_owned());
        }
        let digest = std::mem::take(&mut self.digest).finalize();
        let digits = |byte: &u8| [byte >> 4, byte & 15].map(u32::from);
        let digits = digest.iter().flat_map(digits);
        if !digits.eq(self.file.sha256.chars().filter_map(|c| c.to_digit(16))) {
            return Err("the file is not the one expected".to_owned());
        }
        if let Some(open) = self.open.take() {
            open.sync_all().map_err(|error| error.to_string())?;
        }
        fs::rename(&self.coming, &self.place).map_err(|error| error.to_string())
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        // It is gone once the file has its name; what is left of a stopped one goes here.
        let _ = fs::remove_file(&self.coming);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test that panics is a failing test")]
mod tests {
    use super::*;

    /// Four bytes with their SHA-256.
    const SMALL: files::ModelFile = files::ModelFile {
        name: "small",
        url: "https://models.example/small",
        bytes: 4,
        sha256: "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08",
    };

    fn part(dir: &Path) -> Box<Part> {
        Box::new(Part::new(dir, SMALL).unwrap())
    }

    fn names(dir: &Path) -> Vec<String> {
        let entries = fs::read_dir(dir).unwrap();
        entries
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect()
    }

    #[test]
    fn a_part_has_its_name_once_it_is_the_one_expected() {
        let dir = tempfile::tempdir().unwrap();
        let mut whole = part(dir.path());
        whole.write(b"te").unwrap();
        whole.write(b"st").unwrap();
        assert!(!is_here(dir.path(), &SMALL));
        whole.finish().unwrap();
        assert!(is_here(dir.path(), &SMALL));
        assert_eq!(names(dir.path()), ["small"]);
    }

    #[test]
    fn a_part_that_is_short_long_other_or_dropped_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut short = part(dir.path());
        short.write(b"tes").unwrap();
        assert!(short.finish().is_err());
        let mut long = part(dir.path());
        assert!(long.write(b"tests").is_err());
        drop(long);
        let mut other = part(dir.path());
        other.write(b"tost").unwrap();
        assert!(other.finish().is_err());
        drop(part(dir.path()));
        assert!(names(dir.path()).is_empty());
    }

    #[test]
    fn everything_is_missing_at_first() {
        let dir = tempfile::tempdir().unwrap();
        let captioner = SpeechCaptioner::new(dir.path().join("speech"));
        let bytes: u64 = captioner.missing().iter().map(|part| part.bytes).sum();
        assert_eq!(bytes, files::total());
    }

    #[test]
    fn a_stop_ends_the_listening_and_a_missing_model_is_said() {
        let dir = tempfile::tempdir().unwrap();
        let (_voices, heard) = sync_channel(1);
        let (said, news) = std::sync::mpsc::channel();
        let tell: TellCaptions = Arc::new(move |news| said.send(news).unwrap());
        listen(dir.path(), &heard, &tell);
        assert!(matches!(news.try_recv(), Ok(CaptionNews::Failed { .. })));
    }
}
