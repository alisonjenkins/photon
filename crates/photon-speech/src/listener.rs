//! One person's voice, turned into words as they speak.

use std::collections::VecDeque;

use crate::loudness::Loudness;
use crate::model::{GO, LOOK, Memory, SpeechError, SpeechModel};
use crate::spectrum::{BANDS, Spectrum};
use crate::words::written;

/// Samples kept from before speech is noticed, so that its first sound is not lost: 300 ms.
const BEFORE: usize = 4_800;
/// Samples of quiet that end what is being said: 1.2 s. The model hears up to a second
/// ahead, so what was said last has come out by then.
const ENDS: usize = 19_200;
/// Bytes of text after which a new line starts with the next word.
const LINE: usize = 160;

/// What somebody is saying.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heard {
    /// All of the line so far; it only grows.
    pub text: String,
    /// The line is done, and the next words start another.
    pub ended: bool,
}

/// Listens to one person.
pub struct Listener {
    model: SpeechModel,
    loudness: Loudness,
    before: VecDeque<f32>,
    speech: Option<Speech>,
}

/// Speech that is going on.
struct Speech {
    memory: Memory,
    spectrum: Spectrum,
    steps: Vec<[f32; BANDS]>,
    line: String,
}

impl std::fmt::Debug for Listener {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Listener")
            .field("speaking", &self.speech.is_some())
            .finish_non_exhaustive()
    }
}

impl Listener {
    #[must_use]
    pub fn new(model: SpeechModel) -> Self {
        Self {
            model,
            loudness: Loudness::default(),
            before: VecDeque::new(),
            speech: None,
        }
    }

    /// Whether something is being said, or was until a moment ago.
    #[must_use]
    pub const fn is_speaking(&self) -> bool {
        self.speech.is_some()
    }

    /// Takes `sound`, one channel of [`crate::RATE`] samples a second from -1 to 1, and adds
    /// what changed in the words to `heard`. While nobody speaks it costs next to nothing.
    ///
    /// # Errors
    /// [`SpeechError`] when the model fails; the speech so far is forgotten.
    pub fn hear(&mut self, sound: &[f32], heard: &mut Vec<Heard>) -> Result<(), SpeechError> {
        let speech = self.loudness.take(sound);
        let mut going = if let Some(mut going) = self.speech.take() {
            going.spectrum.take(sound, &mut going.steps);
            going
        } else {
            self.before.extend(sound);
            if !speech {
                let over = self.before.len().saturating_sub(BEFORE);
                self.before.drain(..over);
                return Ok(());
            }
            let mut going = Speech {
                memory: self.model.fresh()?,
                spectrum: Spectrum::new(),
                steps: Vec::new(),
                line: String::new(),
            };
            let before: Vec<f32> = self.before.drain(..).collect();
            going.spectrum.take(&before, &mut going.steps);
            going
        };
        going.write(&self.model, heard)?;
        if self.loudness.quiet() < ENDS {
            self.speech = Some(going);
        } else if !going.line.is_empty() {
            heard.push(going.heard(true));
        }
        Ok(())
    }
}

impl Speech {
    fn heard(&self, ended: bool) -> Heard {
        Heard {
            text: written(&self.line),
            ended,
        }
    }

    /// Writes down what the steps so far say.
    fn write(&mut self, model: &SpeechModel, heard: &mut Vec<Heard>) -> Result<(), SpeechError> {
        while let Some(look) = self.steps.get(..LOOK) {
            let bands = 0..BANDS;
            let sound: Vec<f32> = bands
                .flat_map(|band| look.iter().filter_map(move |step| step.get(band).copied()))
                .collect();
            let said = model.hear(&mut self.memory, &sound)?;
            self.steps.drain(..GO);
            let before = self.line.len();
            for piece in &said {
                if self.line.len() >= LINE && model.pieces.starts_word(*piece) {
                    heard.push(self.heard(true));
                    self.line.clear();
                }
                model.pieces.add(*piece, &mut self.line);
            }
            if self.line.len() != before && !self.line.is_empty() {
                heard.push(self.heard(false));
            }
        }
        Ok(())
    }
}
