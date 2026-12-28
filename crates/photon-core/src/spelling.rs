//! Checking the spelling of what the user writes (spec 021, D5).
//!
//! The dictionary is one installed on the device. It takes some 5 MB of memory, so it is loaded
//! once the user writes something and let go when the check is switched off. What is written
//! is checked here, on this device, and is not logged.

use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use photon_api::session::BoxFuture;
use photon_api::settings::Edit;
use photon_api::settings::Page;
use photon_api::settings::PageGroup;
use photon_api::settings::PageInfo;
use photon_api::settings::Row;
use photon_api::settings::SettingsEditError;
use photon_api::spelling::SpellingFixes;
use photon_platform::dictionaries::Dictionaries;
use photon_text::tr;
use serde::{Deserialize, Serialize};
use spellbook::Dictionary;
use tracing::Instrument as _;

use crate::settings::{Setting, SettingsService};
use crate::settings::transfer::Moved;

mod words;

/// The page's place in the list: after the appearance.
pub const PAGE: PageInfo = PageInfo {
    id: "spelling",
    title: "Spelling",
    group: PageGroup::App,
    order: 22,
};

const CHECK: &str = "check";
const LANGUAGE: &str = "language";
const WORDS: &str = "words";

/// How many corrections are offered.
const FIXES: usize = 5;
/// The longest text that is checked, in bytes: far more than anyone types.
const TEXT_MAX: usize = 32 * 1024;

/// What is kept between starts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct SpellingPrefs {
    check: bool,
    /// The language picked; the desktop's until then.
    language: Option<String>,
    /// The user's own words, in lower case.
    words: BTreeSet<String>,
}

impl Default for SpellingPrefs {
    fn default() -> Self {
        Self {
            check: true,
            language: None,
            words: BTreeSet::new(),
        }
    }
}

impl Setting for SpellingPrefs {
    const KEY: &'static str = "spelling";
}

/// The language and the user's own words travel to another computer.
#[must_use]
pub const fn moved() -> Moved {
    Moved::whole::<SpellingPrefs>()
}

#[derive(Default)]
struct State {
    wired: Option<(Arc<dyn Dictionaries>, Arc<SettingsService>)>,
    /// The language checked in, as the settings and the installed dictionaries say.
    wanted: Option<String>,
    words: BTreeSet<String>,
    /// The dictionary loaded, with its language; none when that one cannot be used.
    loaded: Option<(String, Option<Arc<Dictionary>>)>,
    /// The language being loaded.
    loading: Option<String>,
}

/// Checks spelling, and keeps what the user chose about it.
#[derive(Default)]
pub struct Spelling {
    state: Arc<Mutex<State>>,
}

impl std::fmt::Debug for Spelling {
    // The user's own words stay out of logs.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Spelling").finish_non_exhaustive()
    }
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl State {
    fn dictionary(&self) -> Option<Arc<Dictionary>> {
        let (language, dictionary) = self.loaded.as_ref()?;
        dictionary
            .clone()
            .filter(|_| self.wanted.as_ref() == Some(language))
    }

    fn knows(&self, dictionary: &Dictionary, word: &str) -> bool {
        let plain = word.replace('’', "'");
        dictionary.check(word)
            || dictionary.check(&plain)
            || self.words.contains(&plain.to_lowercase())
    }
}

impl Spelling {
    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    pub(crate) fn wire(&self, dictionaries: Arc<dyn Dictionaries>, settings: Arc<SettingsService>) {
        settings.keep::<SpellingPrefs>();
        self.state().wired = Some((dictionaries, settings));
        self.show();
    }

    /// Show the page with the dictionaries installed now, and take in what is chosen.
    pub(crate) fn show(&self) {
        let Some((dictionaries, settings)) = self.state().wired.clone() else {
            return;
        };
        let prefs = settings.value::<SpellingPrefs>().unwrap_or_default();
        let languages = dictionaries.languages();
        let language = choose(&languages, &prefs, dictionaries.own_language().as_deref());
        settings.show(page(&prefs, &languages, language));
        let mut state = self.state();
        state.wanted = language
            .and_then(|language| languages.get(language).cloned())
            .filter(|_| prefs.check);
        state.words = prefs.words;
        if state.wanted.is_none() {
            state.loaded = None;
        }
    }

    /// Apply `edit` to `row` of the page.
    pub(crate) fn edit(&self, row: &str, edit: &Edit) -> Result<(), SettingsEditError> {
        let wired = self.state().wired.clone();
        let (dictionaries, _) = wired.ok_or_else(|| SettingsEditError::UnknownPage {
            page: PAGE.id.to_owned(),
        })?;
        let unknown = || SettingsEditError::UnknownRow {
            page: PAGE.id.to_owned(),
            row: row.to_owned(),
        };
        match (row, edit) {
            (CHECK, Edit::Toggle(check)) => self.keep(|prefs| prefs.check = *check),
            (LANGUAGE, Edit::Choose(index)) => {
                let language = dictionaries.languages().get(*index).cloned();
                let language = language.ok_or_else(unknown)?;
                self.keep(|prefs| prefs.language = Some(language))
            }
            (WORDS, Edit::Text(text)) => {
                let words = text.split(',').map(own).filter(|word| !word.is_empty());
                let words = words.collect();
                self.keep(|prefs| prefs.words = words)
            }
            _ => Err(unknown()),
        }
    }

    fn keep(&self, change: impl FnOnce(&mut SpellingPrefs)) -> Result<(), SettingsEditError> {
        let Some((_, settings)) = self.state().wired.clone() else {
            return Ok(());
        };
        let mut prefs = settings.value::<SpellingPrefs>().unwrap_or_default();
        change(&mut prefs);
        let kept = settings.set(&prefs).map(drop).map_err(|error| {
            tracing::warn!(%error, "could not keep the spelling settings");
            SettingsEditError::Save {
                page: PAGE.id.to_owned(),
                reason: error.to_string(),
            }
        });
        // Also when it could not be kept: it holds until the next start.
        self.show();
        kept
    }

    pub(crate) fn learn(&self, word: &str) {
        let word = own(word);
        // A failure is logged where it happens; the word holds until the next start.
        let _ = self.keep(|prefs| {
            prefs.words.insert(word);
        });
    }

    pub(crate) fn load(&self) -> Option<BoxFuture<()>> {
        let (dictionaries, language) = {
            let mut state = self.state();
            let language = state.wanted.clone()?;
            let here = state
                .loaded
                .as_ref()
                .is_some_and(|(loaded, _)| *loaded == language);
            if here || state.loading.as_ref() == Some(&language) {
                return None;
            }
            let (dictionaries, _) = state.wired.clone()?;
            state.loading = Some(language.clone());
            drop(state);
            (dictionaries, language)
        };
        let shared = Arc::clone(&self.state);
        let span = tracing::info_span!("spelling.load", language);
        let load = async move {
            let dictionary = read(&*dictionaries, &language);
            let mut state = lock(&shared);
            if state.loading.as_ref() == Some(&language) {
                state.loading = None;
            }
            if state.wanted.as_ref() == Some(&language) {
                state.loaded = Some((language, dictionary));
            }
        };
        Some(Box::pin(load.instrument(span)))
    }

    pub(crate) fn misspelled(&self, text: &str, typing: Option<usize>) -> Vec<Range<usize>> {
        let state = self.state();
        let Some(dictionary) = state.dictionary().filter(|_| text.len() <= TEXT_MAX) else {
            return Vec::new();
        };
        let wrong = words::words(text)
            .into_iter()
            .filter(|at| typing != Some(at.end))
            .filter(|at| {
                text.get(at.clone())
                    .is_some_and(|word| !state.knows(&dictionary, word))
            })
            .collect();
        drop(state);
        wrong
    }

    pub(crate) fn fixes(&self, text: &str, at: Range<usize>) -> Option<BoxFuture<SpellingFixes>> {
        let word: Arc<str> = text.get(at.clone())?.into();
        let dictionary = self.state().dictionary()?;
        Some(Box::pin(
            async move {
                let mut found = Vec::new();
                dictionary.suggest(&word, &mut found);
                let words = found.into_iter().take(FIXES).map(Into::into).collect();
                SpellingFixes { at, word, words }
            }
            .instrument(tracing::info_span!("spelling.fixes")),
        ))
    }
}

/// `word` as the user's own words are kept.
fn own(word: &str) -> String {
    word.trim().replace('’', "'").to_lowercase()
}

fn read(dictionaries: &dyn Dictionaries, language: &str) -> Option<Arc<Dictionary>> {
    let files = dictionaries
        .read(language)
        .inspect_err(|error| tracing::warn!(%error, "could not read the dictionary"))
        .ok()?;
    Dictionary::new(&files.affixes, &files.words)
        .inspect_err(|error| tracing::warn!(%error, "could not use the dictionary"))
        .ok()
        .map(Arc::new)
}

/// The place in `languages` of the one to check in: the one picked, or else the desktop's
/// `own`, or else another of that language, such as `en_US` for `en_AU`.
fn choose(languages: &[String], prefs: &SpellingPrefs, own: Option<&str>) -> Option<usize> {
    let find = |wanted: &str| languages.iter().position(|language| language == wanted);
    let base = |language: &str| language.split(['_', '-']).next().map(str::to_owned);
    prefs.language.as_deref().and_then(find).or_else(|| {
        let own = own?;
        find(own).or_else(|| {
            let same = |language: &String| base(language) == base(own);
            languages.iter().position(same)
        })
    })
}

fn page(prefs: &SpellingPrefs, languages: &[String], language: Option<usize>) -> Page {
    let rows = if languages.is_empty() {
        vec![Row::note("none", "No spelling dictionaries found").hint(
            "Photon uses the Hunspell dictionaries of your system. Install one for your \
                 language, then open these settings again.",
        )]
    } else {
        vec![
            Row::toggle(CHECK, "Check spelling as I write", prefs.check).hint(
                "Misspelled words turn red. Right-click one, or press the Menu key in it, for \
                 corrections. Your messages are checked on this computer only.",
            ),
            Row::choice(
                LANGUAGE,
                "Language",
                languages.iter().map(|language| name_of(language)),
                language.unwrap_or(languages.len()),
            ),
            Row::text(
                WORDS,
                "Words you added",
                prefs.words.iter().cloned().collect::<Vec<_>>().join(", "),
                "None yet",
            )
            .hint("Never marked as misspelled. Put a comma between them."),
        ]
    };
    Page { info: PAGE, rows }
}

/// The name of `language`, such as "English (GB)" for `en_GB`.
fn name_of(language: &str) -> String {
    let (base, region) = language
        .split_once(['_', '-'])
        .map_or((language, None), |(base, region)| (base, Some(region)));
    let name = match base {
        "cs" => "Czech",
        "da" => "Danish",
        "de" => "German",
        "el" => "Greek",
        "en" => "English",
        "es" => "Spanish",
        "fi" => "Finnish",
        "fr" => "French",
        "ga" => "Irish",
        "it" => "Italian",
        "nb" | "nn" | "no" => "Norwegian",
        "nl" => "Dutch",
        "pl" => "Polish",
        "pt" => "Portuguese",
        "ru" => "Russian",
        "sv" => "Swedish",
        "uk" => "Ukrainian",
        "cy" => "Welsh",
        _ => return language.to_owned(),
    };
    let name = tr(name);
    region.map_or_else(|| name.to_owned(), |region| format!("{name} ({region})"))
}
