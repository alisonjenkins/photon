//! The languages Photon can speak.

use crate::Catalogue;

/// A language Photon's texts are in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    English,
    German,
}

impl Language {
    /// Every language, English first and the others by their own names.
    pub const ALL: [Self; 2] = [Self::English, Self::German];

    /// Its ISO 639 code, which settings files keep and its translations are named after.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::German => "de",
        }
    }

    /// What its speakers call it. Never translated, so that everyone finds their own.
    #[must_use]
    pub const fn own_name(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::German => "Deutsch",
        }
    }

    /// What stands before the decimals of a number.
    #[must_use]
    pub const fn decimal_mark(self) -> char {
        match self {
            Self::English => '.',
            Self::German => ',',
        }
    }

    /// The language with this code.
    #[must_use]
    pub fn of_code(code: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|language| language.code() == code)
    }

    /// The language of a computer's `locale`, such as `de_AT.UTF-8` or a browser's `de-AT`;
    /// `None` when Photon does not speak it.
    #[must_use]
    pub fn of_locale(locale: &str) -> Option<Self> {
        let code = locale.split(['_', '-', '.', '@']).next()?;
        Self::of_code(&code.to_ascii_lowercase())
    }

    /// Its texts. English has none of its own: it is what the others are looked up by.
    #[must_use]
    pub fn catalogue(self) -> Catalogue {
        match self {
            Self::English => Catalogue::default(),
            Self::German => Catalogue::read(self, include_str!("../po/de.po")),
        }
    }

    /// Which of a text's forms is for `n` things, in the order its `.po` file has them.
    pub(crate) const fn form(self, n: u64) -> usize {
        match self {
            Self::English | Self::German => {
                if n == 1 {
                    0
                } else {
                    1
                }
            }
        }
    }

    /// How many forms a text about a number has.
    #[cfg(test)]
    pub(crate) const fn forms(self) -> usize {
        match self {
            Self::English | Self::German => 2,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_locale_names_its_language_wherever_it_is_spoken() {
        for locale in ["de", "de_DE", "de_AT.UTF-8", "de-CH", "de_DE@euro", "DE"] {
            assert_eq!(
                Language::of_locale(locale),
                Some(Language::German),
                "{locale}"
            );
        }
        assert_eq!(Language::of_locale("en_GB.UTF-8"), Some(Language::English));
    }

    #[test]
    fn a_language_photon_does_not_speak_is_none() {
        for locale in ["", "C", "C.UTF-8", "POSIX", "fr_FR", "den"] {
            assert_eq!(Language::of_locale(locale), None, "{locale}");
        }
    }

    #[test]
    fn every_language_is_found_by_its_code() {
        for language in Language::ALL {
            assert_eq!(Language::of_code(language.code()), Some(language));
        }
    }
}
