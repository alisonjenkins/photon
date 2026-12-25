//! The texts of one language, looked up by their English.

use std::collections::HashMap;

use crate::Language;
use crate::po;

/// The translations of one language.
#[derive(Debug, Default)]
pub struct Catalogue {
    language: Language,
    texts: HashMap<String, Forms>,
}

/// A text's translation. A text about a number of things has one for each form.
#[derive(Debug)]
struct Forms(Vec<String>);

impl Catalogue {
    /// The texts of `language` in `file`, a gettext file.
    pub(crate) fn read(language: Language, file: &str) -> Self {
        let texts = po::entries(file)
            .into_iter()
            .filter(po::Entry::is_ready)
            .map(|entry| (entry.english, Forms(entry.translated)))
            .collect();
        Self { language, texts }
    }

    /// The translation of `text`.
    #[must_use]
    pub fn find(&self, text: &str) -> Option<&str> {
        self.texts.get(text)?.0.first().map(String::as_str)
    }

    /// The translation, for `n` things, of the text whose English for one is `one`.
    #[must_use]
    pub fn find_plural(&self, n: u64, one: &str) -> Option<&str> {
        let forms = &self.texts.get(one)?.0;
        forms.get(self.language.form(n)).map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = r#"
msgid ""
msgstr "Language: de\n"

msgid "Leave room"
msgstr "Raum verlassen"

msgid "One reply"
msgid_plural "{n} replies"
msgstr[0] "Eine Antwort"
msgstr[1] "{n} Antworten"

msgid "Not yet"
msgstr ""

#, fuzzy
msgid "Unsure"
msgstr "Geraten"
"#;

    fn german() -> Catalogue {
        Catalogue::read(Language::German, FILE)
    }

    #[test]
    fn a_text_is_found_by_its_english() {
        assert_eq!(german().find("Leave room"), Some("Raum verlassen"));
        assert_eq!(german().find("Join room"), None);
    }

    #[test]
    fn a_number_takes_the_form_its_language_has_for_it() {
        let texts = german();
        assert_eq!(texts.find_plural(1, "One reply"), Some("Eine Antwort"));
        assert_eq!(texts.find_plural(0, "One reply"), Some("{n} Antworten"));
        assert_eq!(texts.find_plural(7, "One reply"), Some("{n} Antworten"));
    }

    #[test]
    fn what_is_not_translated_or_marked_unsure_is_not_used() {
        assert_eq!(german().find("Not yet"), None);
        assert_eq!(german().find("Unsure"), None);
        assert_eq!(german().find(""), None, "the file's own notes are no text");
    }
}
