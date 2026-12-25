//! Messages in another language, served through `TranslationsApi` (spec 021 B68).

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

use photon_api::EventId;
use photon_api::Observable;
use photon_api::formatted::Block;
use photon_api::formatted::TextRun;
use photon_api::timeline::TimelineRow;
use photon_api::translations::Language;
use photon_api::translations::Translation;
use photon_api::translations::TranslationAsk;
use photon_api::translations::TranslationState;
use photon_api::translations::TranslationsVm;
use photon_platform::translator::KnownLanguage;
use photon_platform::translator::Translator;
use serde::Deserialize;
use serde::Serialize;

use crate::client_port::FileFetcher;
use crate::media::off_thread;
use crate::model_parts::Progress;
use crate::model_parts::bytes_of;
use crate::model_parts::fetch_parts;
use crate::request_ui_wake;
use crate::settings::Setting;
use crate::settings::SettingsService;
use crate::settings::transfer::Moved;

/// What messages are put into until the user picks something else and the desktop's language is
/// not known.
const ENGLISH: &str = "en";

/// What is kept between starts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct TranslationPrefs {
    /// The language picked to put messages into; the desktop's until then.
    into: Option<String>,
}

impl Setting for TranslationPrefs {
    const KEY: &'static str = "translation";
}

#[must_use]
pub const fn moved() -> Moved {
    Moved::whole::<TranslationPrefs>()
}

pub struct Translations {
    vm: Observable<TranslationsVm>,
    state: Mutex<State>,
    /// Held while languages are fetched. A second fetch would write to the same files.
    fetching: Arc<futures_util::lock::Mutex<()>>,
}

#[derive(Default)]
struct State {
    /// Set once by the frontend, where the platform can translate.
    wired: Option<(Arc<dyn Translator>, Arc<SettingsService>)>,
    /// Counts what was asked for, so that a late answer to an old asking is not taken for new.
    turn: u64,
    held: HashMap<EventId, Held>,
    /// The versions of the lists of messages that [`Translations::follow`] saw last.
    seen: [[u64; 2]; 2],
}

struct Held {
    turn: u64,
    /// The words it is of.
    of: String,
    shown: Translation,
}

/// A translation to make.
pub struct Work {
    translator: Arc<dyn Translator>,
    event: EventId,
    turn: u64,
    from: Arc<str>,
    into: Arc<str>,
    text: String,
    fetch: bool,
}

impl std::fmt::Debug for Translations {
    // What people wrote stays out of logs.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Translations").finish_non_exhaustive()
    }
}

impl Default for Translations {
    fn default() -> Self {
        Self {
            vm: Observable::new(TranslationsVm::default(), request_ui_wake),
            state: Mutex::default(),
            fetching: Arc::default(),
        }
    }
}

impl Translations {
    pub const fn vm(&self) -> &Observable<TranslationsVm> {
        &self.vm
    }

    pub fn use_translator(&self, translator: Arc<dyn Translator>, settings: Arc<SettingsService>) {
        settings.keep::<TranslationPrefs>();
        let listed = |known: Vec<KnownLanguage>| {
            let known = known.into_iter();
            known.map(|KnownLanguage { code, name }| Language { code, name }).collect()
        };
        let mut state = self.lock();
        let shown = TranslationsVm {
            from: listed(translator.languages_read()),
            into: listed(translator.languages_written()),
            messages: HashMap::new(),
        };
        state.wired = Some((translator, settings));
        self.vm.publish(shown);
        drop(state);
    }

    pub fn clear(&self) {
        let mut state = self.lock();
        state.held.clear();
        self.publish(&state);
        drop(state);
    }

    /// Forget what is of a message that was deleted or says something else by now. `row_of` gives
    /// the row of a message on show, and the lists it is in have these `versions`.
    pub fn follow(&self, versions: [[u64; 2]; 2], row_of: impl Fn(&EventId) -> Option<TimelineRow>) {
        let mut state = self.lock();
        if state.held.is_empty() || state.seen == versions {
            return;
        }
        state.seen = versions;
        let before = state.held.len();
        // One that is not on show is looked at when it is again.
        state.held.retain(|event, held| row_of(event).is_none_or(|row| words(&row) == held.of));
        if state.held.len() != before {
            self.publish(&state);
        }
        drop(state);
    }

    pub fn hide(&self, event: &EventId) {
        let mut state = self.lock();
        state.held.remove(event);
        self.publish(&state);
        drop(state);
    }

    /// Takes in that the user wants `row`, the message `event`, translated. `more` is what its
    /// sender wrote besides. Gives what is to be done now.
    pub fn ask(
        &self,
        event: &EventId,
        row: &TimelineRow,
        more: &str,
        ask: TranslationAsk,
    ) -> Option<Work> {
        let mut state = self.lock();
        let (translator, settings) = state.wired.clone()?;
        let of = words(row);
        let into = self.into(&*translator, &settings, ask.into.as_deref());
        let text = of.clone();
        let before = state.held.get(event).and_then(|held| held.shown.from.clone());
        let from = ask.from.or(before).or_else(|| {
            let told = translator.guess(&text, more);
            if told.as_ref() != Some(&into) {
                return told;
            }
            // Who asks does not read it as their own language: the other messages may mislead.
            translator.guess(&text, "").or(told)
        });
        state.turn = state.turn.wrapping_add(1);
        let turn = state.turn;
        let (shown, work) = match &from {
            None => (TranslationState::WhichLanguage, None),
            Some(from) if *from == into => (TranslationState::Same, None),
            Some(from) => match bytes_of(&translator.missing(from, &into)) {
                bytes if bytes > 0 && !ask.fetch => (TranslationState::NeedsModel { bytes }, None),
                bytes => {
                    let shown = if bytes > 0 {
                        TranslationState::Fetching { percent: 0 }
                    } else {
                        TranslationState::Working
                    };
                    let work = Work {
                        translator,
                        event: event.clone(),
                        turn,
                        from: Arc::clone(from),
                        into: Arc::clone(&into),
                        text,
                        fetch: bytes > 0,
                    };
                    (shown, Some(work))
                }
            },
        };
        let shown = Translation {
            from,
            into,
            state: shown,
        };
        state.held.insert(event.clone(), Held { turn, of, shown });
        self.publish(&state);
        drop(state);
        work
    }

    /// The language to put messages into: the one `picked` now, which is kept, or before, or
    /// the desktop's.
    fn into(
        &self,
        translator: &dyn Translator,
        settings: &SettingsService,
        picked: Option<&str>,
    ) -> Arc<str> {
        let vm = self.vm.snapshot();
        let known = |code: &str| {
            let mut all = vm.into.iter();
            all.find(|language| *language.code == *code)
                .map(|language| Arc::clone(&language.code))
        };
        if let Some(picked) = picked.and_then(known) {
            let prefs = TranslationPrefs {
                into: Some(picked.to_string()),
            };
            if let Err(error) = settings.set(&prefs) {
                tracing::warn!(%error, "could not keep the language to translate into");
            }
            return picked;
        }
        let kept = settings.value::<TranslationPrefs>().unwrap_or_default().into;
        kept.as_deref()
            .and_then(known)
            .or_else(|| translator.own_language().as_deref().and_then(known))
            .unwrap_or_else(|| ENGLISH.into())
    }

    /// Does `work`, fetching with `fetcher` what it needs.
    pub async fn work(self: Arc<Self>, work: Work, fetcher: Result<FileFetcher, String>) {
        if work.fetch
            && let Err(reason) = self.fetch(&work, fetcher).await
        {
            return self.failed(&work, reason);
        }
        if !self.show(&work, TranslationState::Working) {
            return;
        }
        let Work {
            translator,
            from,
            into,
            text,
            ..
        } = &work;
        let (translator, from) = (Arc::clone(translator), Arc::clone(from));
        let (into, text) = (Arc::clone(into), text.clone());
        let (shared, event, turn) = (Arc::clone(&self), work.event.clone(), work.turn);
        let said = off_thread(move || {
            translator.translate(&from, &into, &text, &|| shared.is_wanted(&event, turn))
        })
        .await;
        match said.unwrap_or_else(|| Err("the translator broke off".to_owned())) {
            Ok(said) => {
                self.show(&work, TranslationState::Done(said.into()));
            }
            Err(reason) => self.failed(&work, reason),
        }
    }

    async fn fetch(
        self: &Arc<Self>,
        work: &Work,
        fetcher: Result<FileFetcher, String>,
    ) -> Result<(), String> {
        let _alone = self.fetching.lock().await;
        // Another message may have wanted the same languages.
        let missing = work.translator.missing(&work.from, &work.into);
        let begin = |part: &_| work.translator.begin(part);
        let (shared, event, turn) = (Arc::clone(self), work.event.clone(), work.turn);
        let progress: Progress = Arc::new(move |percent| {
            shared.show_as(&event, turn, TranslationState::Fetching { percent })
        });
        fetch_parts(&fetcher?, &missing, &begin, &progress).await
    }

    fn failed(&self, work: &Work, reason: String) {
        if !self.is_wanted(&work.event, work.turn) {
            return;
        }
        tracing::warn!(%reason, from = %work.from, into = %work.into, "a message was not translated");
        let reason = reason.into();
        self.show(work, TranslationState::Failed { reason });
    }

    fn show(&self, work: &Work, state: TranslationState) -> bool {
        self.show_as(&work.event, work.turn, state)
    }

    /// Whether what `turn` of `event` was asked for is still to be shown.
    fn is_wanted(&self, event: &EventId, turn: u64) -> bool {
        self.lock().held.get(event).is_some_and(|held| held.turn == turn)
    }

    /// Say how `turn` of `event` is doing; `false` when it is not wanted any more.
    fn show_as(&self, event: &EventId, turn: u64, now: TranslationState) -> bool {
        let mut state = self.lock();
        let held = state.held.get_mut(event).filter(|held| held.turn == turn);
        let wanted = held.is_some();
        if let Some(held) = held
            && held.shown.state != now
        {
            held.shown.state = now;
            self.publish(&state);
        }
        drop(state);
        wanted
    }

    /// Publishes with `state` held, so that publishes keep order.
    fn publish(&self, state: &State) {
        let before = self.vm.snapshot();
        let held = state.held.iter();
        let shown = TranslationsVm {
            from: Arc::clone(&before.from),
            into: Arc::clone(&before.into),
            messages: held.map(|(event, held)| (event.clone(), held.shown.clone())).collect(),
        };
        if *before != shown {
            self.vm.publish(shown);
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What `row` says, each paragraph on a line of its own, without its code.
pub fn words(row: &TimelineRow) -> String {
    let Some(formatted) = &row.formatted else {
        return row.body.to_string();
    };
    // The sender can make the plain body say something else.
    let mut said = String::new();
    say(&formatted.blocks, &mut said);
    said.trim_end().to_owned()
}

fn say(blocks: &[Block], said: &mut String) {
    let runs = |runs: &[TextRun], said: &mut String| {
        for run in runs {
            said.push_str(&run.text);
        }
        said.push('\n');
    };
    for block in blocks {
        match block {
            Block::Paragraph(text) | Block::Heading { text, .. } => runs(text, said),
            Block::Quote(quoted) => say(quoted, said),
            Block::List { items, .. } => {
                for item in items.iter() {
                    said.push_str("- ");
                    say(item, said);
                }
            }
            Block::Code(_) | Block::Rule => {}
            Block::Table(table) => {
                for cell in table.rows.iter().flat_map(|row| row.iter()) {
                    runs(cell, said);
                }
            }
        }
    }
}
