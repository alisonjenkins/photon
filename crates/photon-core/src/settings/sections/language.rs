//! The language Photon's own texts are in: a row at the top of the appearance page.

use photon_api::settings::{Edit, Row, SettingsEditError};
use photon_text::Language;
use serde::{Deserialize, Serialize};

use super::appearance::PAGE;
use crate::settings::{Setting, SettingsService};

/// The row of the choice.
pub const ROW: &str = "language";

/// The language chosen, by its code. One this version does not speak is the computer's.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LanguagePrefs {
    /// `None` for the computer's own language.
    language: Option<String>,
}

impl Setting for LanguagePrefs {
    const KEY: &'static str = "language";
}

impl LanguagePrefs {
    fn chosen(&self) -> Option<Language> {
        self.language.as_deref().and_then(Language::of_code)
    }

    /// The language to speak on a computer set to `locale`, English when Photon does not
    /// speak that one.
    fn language(&self, locale: Option<&str>) -> Language {
        self.chosen()
            .or_else(|| locale.and_then(Language::of_locale))
            .unwrap_or_default()
    }

    fn row(&self) -> Row {
        let options =
            std::iter::once("Same as the computer").chain(Language::ALL.map(Language::own_name));
        let selected = self
            .chosen()
            .and_then(|chosen| {
                Language::ALL
                    .iter()
                    .position(|language| *language == chosen)
            })
            .map_or(0, |index| index.saturating_add(1));
        Row::choice(ROW, "Language", options, selected)
            .hint("Used from the next start of Photon. What is not translated yet is in English.")
    }
}

/// Speak the language that `settings` choose, on a computer set to `locale` such as
/// `de_DE.UTF-8`, and show the choice on the appearance page.
///
/// Call it before [`Core::with_settings`](crate::Core::with_settings), so that the core's
/// first texts are in that language already.
pub fn speak_as_chosen(settings: &SettingsService, locale: Option<&str>) {
    settings.keep::<LanguagePrefs>();
    let prefs = settings.value::<LanguagePrefs>().unwrap_or_default();
    let language = prefs.language(locale);
    if !photon_text::speak(language) {
        tracing::warn!("a language was chosen before; it stays until the next start");
    }
    tracing::info!(language = language.code(), "language.chosen");
    show(settings, &prefs);
}

fn show(settings: &SettingsService, prefs: &LanguagePrefs) {
    settings.show_above(PAGE.id, ROW, vec![prefs.row()]);
}

/// Keep the language that `edit` picks for the next start.
pub(crate) fn edit(settings: &SettingsService, edit: &Edit) -> Result<(), SettingsEditError> {
    let picked = match edit {
        Edit::Choose(0) => Some(None),
        Edit::Choose(index) => index
            .checked_sub(1)
            .and_then(|index| Language::ALL.get(index))
            .map(|language| Some(language.code().to_owned())),
        _ => None,
    };
    let Some(language) = picked else {
        return Err(SettingsEditError::UnknownRow {
            page: PAGE.id.to_owned(),
            row: ROW.to_owned(),
        });
    };
    let prefs = LanguagePrefs { language };
    let kept = settings.set(&prefs);
    show(settings, &prefs);
    kept.map(drop).map_err(|error| SettingsEditError::Save {
        page: PAGE.id.to_owned(),
        reason: error.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice(code: &str) -> LanguagePrefs {
        LanguagePrefs {
            language: Some(code.to_owned()),
        }
    }

    #[test]
    fn with_nothing_chosen_the_computers_language_is_spoken() {
        let prefs = LanguagePrefs::default();
        assert_eq!(prefs.language(Some("de_AT.UTF-8")), Language::German);
        assert_eq!(prefs.language(Some("tlh")), Language::English);
        assert_eq!(prefs.language(None), Language::English);
    }

    #[test]
    fn a_language_chosen_is_spoken_whatever_the_computer_has() {
        assert_eq!(choice("en").language(Some("de_DE")), Language::English);
        assert_eq!(choice("de").language(None), Language::German);
    }

    #[test]
    fn a_language_from_a_newer_photon_is_the_computers() {
        assert_eq!(choice("tlh").language(Some("de_DE")), Language::German);
    }
}
