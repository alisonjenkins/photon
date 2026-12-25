//! Writes down what the people in a call say (spec 021 B16), with the speech model kept in
//! the user's data folder.
//!
//! One thread does the listening while captions are on. It reads the model first; what is
//! said meanwhile waits. Out of a captioned call there is no thread and no model in memory.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::time::{Duration, Instant};

use photon_media::voice_tap;
use photon_platform::captions::{CaptionNews, Captioner, ModelPart, PartWriter, TellCaptions};
use photon_speech::{Listener, ModelBytes, RATE, SpeechModel, Thinner, files};
use photon_types::AudioFrame;

use crate::model_file;
use crate::model_file::Part;
use crate::model_file::is_here;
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

impl Captioner for SpeechCaptioner {
    fn missing(&self) -> Vec<ModelPart> {
        files::ALL
            .iter()
            .filter(|file| !is_here(&self.dir, file.name, file.bytes))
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
        Ok(Box::new(Part::new(&self.dir, file.name, file.bytes, file.sha256)?))
    }

    fn kept_bytes(&self) -> u64 {
        model_file::kept_bytes(&self.dir)
    }

    fn forget(&self) -> Result<(), String> {
        model_file::forget(&self.dir)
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

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test that panics is a failing test")]
mod tests {
    use super::*;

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
