//! The settings page that says which models were downloaded, how much room they take, and
//! deletes them (spec 021 B16 and B68).

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

use photon_api::media::format_size;
use photon_api::settings::Edit;
use photon_api::settings::Page;
use photon_api::settings::PageGroup;
use photon_api::settings::PageInfo;
use photon_api::settings::Row;
use photon_api::settings::SettingsEditError;
use photon_platform::captions::Captioner;
use photon_platform::translator::Translator;
use photon_text::tr;

use crate::settings::SettingsService;

/// The page's place in the list: after the message search, which also takes room.
pub const PAGE: PageInfo = PageInfo {
    id: "models",
    title: "Downloaded models",
    group: PageGroup::Computer,
    order: 72,
};

const SPEECH: &str = "speech";
const LANGUAGES: &str = "languages";
const NONE: &str = "none";
const DELETE: &str = "delete";

/// What a frontend handed over that keeps models.
#[derive(Default)]
struct State {
    settings: Option<Arc<SettingsService>>,
    speech: Option<Arc<dyn Captioner>>,
    translator: Option<Arc<dyn Translator>>,
}

#[derive(Default)]
pub struct FetchedModels {
    state: Mutex<State>,
}

impl std::fmt::Debug for FetchedModels {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FetchedModels").finish_non_exhaustive()
    }
}

impl FetchedModels {
    pub fn use_speech(&self, model: Arc<dyn Captioner>, settings: Arc<SettingsService>) {
        let mut state = self.state();
        state.speech = Some(model);
        state.settings = Some(settings);
        show(&state);
        drop(state);
    }

    pub fn use_translator(&self, translator: Arc<dyn Translator>, settings: Arc<SettingsService>) {
        let mut state = self.state();
        state.translator = Some(translator);
        state.settings = Some(settings);
        show(&state);
        drop(state);
    }

    /// Show the page with what is here now, where anything can be.
    pub fn show(&self) {
        show(&self.state());
    }

    /// Apply `edit` to `row` of the page.
    pub fn edit(&self, row: &str, edit: &Edit) -> Result<(), SettingsEditError> {
        let state = self.state();
        let gone = match (row, edit, &state.speech, &state.translator) {
            (SPEECH, Edit::Action(DELETE), Some(speech), _) => speech.forget(),
            (LANGUAGES, Edit::Action(DELETE), _, Some(translator)) => translator.forget(),
            _ => {
                return Err(SettingsEditError::UnknownRow {
                    page: PAGE.id.to_owned(),
                    row: row.to_owned(),
                });
            }
        };
        // Also when not all of it went.
        show(&state);
        drop(state);
        gone.map_err(|reason| {
            tracing::warn!(%reason, row, "a downloaded model was not deleted");
            SettingsEditError::Save {
                page: PAGE.id.to_owned(),
                reason,
            }
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn show(state: &State) {
    let Some(settings) = &state.settings else {
        return;
    };
    let speech = state.speech.as_ref().map(|speech| speech.kept_bytes());
    let speech = speech.filter(|bytes| *bytes > 0).map(|bytes| {
        Row::value(SPEECH, "Speech to text", format_size(bytes))
            .hint("For captions in calls and for reading voice messages.")
            .action(DELETE, "Delete")
    });
    let languages = state.translator.as_ref().map(|translator| translator.kept());
    let languages = languages.filter(|kept| kept.bytes > 0).map(|kept| {
        let own = |name| photon_text::find(name).unwrap_or(name);
        let names: Vec<&str> = kept.names.iter().map(|name| own(&**name)).collect();
        Row::value(LANGUAGES, "Translation", format_size(kept.bytes))
            .hint(tr!(
                "{languages}. For translating messages.",
                languages = names.join(", ")
            ))
            .action(DELETE, "Delete all")
    });
    let mut rows: Vec<_> = speech.into_iter().chain(languages).collect();
    if rows.is_empty() {
        rows.push(Row::note(NONE, "Nothing is downloaded").hint(
            "Captions, reading voice messages and translating need models. Photon asks before it \
             downloads one, and lists it here.",
        ));
    }
    settings.show(Page { info: PAGE, rows });
}
