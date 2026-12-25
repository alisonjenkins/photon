//! The voice messages written out as text, served through `VoiceTextsApi` (spec 021 M6).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use photon_api::Observable;
use photon_api::media::MediaKey;
use photon_api::voice_texts::{VoiceText, VoiceTextsVm};
use photon_platform::voice_player::{VoiceClip, VoiceRun};
use photon_platform::voice_writer::{VoiceWords, VoiceWriter};

use crate::request_ui_wake;
use crate::speech_model::SpeechModel;

pub struct VoiceTexts {
    vm: Observable<VoiceTextsVm>,
    state: Mutex<State>,
}

/// What writes a message out, and what that needs.
#[derive(Clone)]
struct Means {
    writer: Arc<dyn VoiceWriter>,
    model: Arc<SpeechModel>,
}

#[derive(Default)]
struct State {
    /// Set once by the frontend, where the platform can write down speech.
    means: Option<Means>,
    /// Counts what was asked for, so that late words of an old asking are not taken for new.
    turn: u64,
    held: HashMap<MediaKey, Held>,
}

struct Held {
    turn: u64,
    text: VoiceText,
    /// Stops the writing when it goes.
    run: Option<VoiceRun>,
}

/// What there is to do for a message.
pub enum Asked {
    Nothing,
    /// Write it out as this turn, after the model was fetched where that is missing.
    Write {
        turn: u64,
        fetch: Option<Arc<SpeechModel>>,
    },
}

impl Default for VoiceTexts {
    fn default() -> Self {
        Self {
            vm: Observable::new(VoiceTextsVm::default(), request_ui_wake),
            state: Mutex::default(),
        }
    }
}

impl VoiceTexts {
    pub const fn vm(&self) -> &Observable<VoiceTextsVm> {
        &self.vm
    }

    /// Write messages out with `writer`, which needs `model`.
    pub fn use_writer(&self, writer: Arc<dyn VoiceWriter>, model: Arc<SpeechModel>) {
        let mut state = self.lock();
        state.means = Some(Means { writer, model });
        self.publish(&state);
        drop(state);
    }

    /// Hide every text, and stop writing.
    pub fn clear(&self) {
        let mut state = self.lock();
        let gone = std::mem::take(&mut state.held);
        self.publish(&state);
        drop(state);
        drop(gone);
    }

    pub fn hide(&self, key: &MediaKey) {
        let mut state = self.lock();
        let gone = state.held.remove(key);
        self.publish(&state);
        drop(state);
        drop(gone);
    }

    /// The user wants the text of `key`, and lets the model be `fetch`ed for it or not.
    pub fn ask(&self, key: &MediaKey, fetch: bool) -> Asked {
        let mut state = self.lock();
        let Some(means) = state.means.clone() else {
            return Asked::Nothing;
        };
        let under_way = |held: &Held| {
            matches!(
                held.text,
                VoiceText::Fetching { .. } | VoiceText::Writing(_) | VoiceText::Written(_)
            )
        };
        if state.held.get(key).is_some_and(under_way) {
            return Asked::Nothing;
        }
        state.turn = state.turn.wrapping_add(1);
        let turn = state.turn;
        let bytes = means.model.missing_bytes();
        let (text, asked) = match (bytes, fetch) {
            (0, _) => (
                VoiceText::Writing(Arc::default()),
                Asked::Write { turn, fetch: None },
            ),
            (_, true) => (
                VoiceText::Fetching { percent: 0 },
                Asked::Write {
                    turn,
                    fetch: Some(means.model),
                },
            ),
            (bytes, false) => (VoiceText::NeedsModel { bytes }, Asked::Nothing),
        };
        let run = None;
        state.held.insert(key.clone(), Held { turn, text, run });
        self.publish(&state);
        drop(state);
        asked
    }

    /// Say how `turn` of `key` is doing; `false` when it is not wanted any more.
    pub fn show(&self, key: &MediaKey, turn: u64, text: VoiceText) -> bool {
        let mut state = self.lock();
        let held = state.held.get_mut(key).filter(|held| held.turn == turn);
        let wanted = held.is_some();
        if let Some(held) = held
            && held.text != text
        {
            held.text = text;
            self.publish(&state);
        }
        drop(state);
        wanted
    }

    /// Write out `clip`, which is `turn` of `key`, or say that it did not come.
    pub fn write(self: &Arc<Self>, key: &MediaKey, turn: u64, clip: Result<VoiceClip, String>) {
        let clip = match clip {
            Ok(clip) => clip,
            Err(reason) => {
                self.failed(key, turn, reason);
                return;
            }
        };
        let writer = self.lock().means.as_ref().map(|means| Arc::clone(&means.writer));
        let Some(writer) = writer.filter(|_| self.show(key, turn, VoiceText::Writing(Arc::default())))
        else {
            return;
        };
        let (texts, said) = (Arc::downgrade(self), key.clone());
        let run = writer.write(
            clip,
            Arc::new(move |words| {
                let Some(texts) = texts.upgrade() else {
                    return;
                };
                match words {
                    VoiceWords::SoFar(words) => {
                        texts.show(&said, turn, VoiceText::Writing(words.into()));
                    }
                    VoiceWords::All(words) => {
                        texts.show(&said, turn, VoiceText::Written(words.into()));
                    }
                    VoiceWords::Failed { reason } => texts.failed(&said, turn, reason),
                }
            }),
        );
        let mut state = self.lock();
        // Hidden meanwhile, the run is dropped here, which stops it.
        if let Some(held) = state.held.get_mut(key).filter(|held| held.turn == turn) {
            held.run = Some(run);
        }
        drop(state);
    }

    pub fn failed(&self, key: &MediaKey, turn: u64, reason: String) {
        tracing::warn!(%reason, "a voice message was not written out");
        self.show(key, turn, VoiceText::Failed { reason: reason.into() });
    }

    /// Publishes with `state` held, so that publishes keep order.
    fn publish(&self, state: &State) {
        let texts = state.held.iter();
        let shown = VoiceTextsVm {
            offered: state.means.is_some(),
            texts: texts.map(|(key, held)| (key.clone(), held.text.clone())).collect(),
        };
        if *self.vm.snapshot() != shown {
            self.vm.publish(shown);
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
