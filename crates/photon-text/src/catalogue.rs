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

/// What the English `text` is kept under when it is only for `context`.
fn in_context(context: &str, text: &str) -> String {
    format!("{context}\u{4}{text}")
}

impl Catalogue {
    /// The texts of `language` in `file`, a gettext file.
    pub(crate) fn read(language: Language, file: &str) -> Self {
        let texts = po::entries(file)
            .into_iter()
            .filter(po::Entry::is_ready)
            .map(|entry| {
                let key = match &entry.context {
                    Some(context) => in_context(context, &entry.english),
                    None => entry.english,
                };
                (key, Forms(entry.translated))
            })
            .collect();
        Self { language, texts }
    }

    /// The translation of `text`.
    #[must_use]
    pub fn find(&self, text: &str) -> Option<&str> {
        self.texts.get(text)?.0.first().map(String::as_str)
    }

    /// The translation of `text` where `context` shows it, or else the one for everywhere.
    #[must_use]
    pub fn find_in(&self, context: &str, text: &str) -> Option<&str> {
        self.find(&in_context(context, text)).or_else(|| self.find(text))
    }

    /// The translation, for `n` things, of the text whose English for one is `one`.
    #[must_use]
    pub fn find_plural(&self, n: u64, one: &str) -> Option<&str> {
        let forms = &self.texts.get(one)?.0;
        forms.get(self.language.form(n)).map(String::as_str)
    }

    /// What stands before the decimals of a number.
    #[must_use]
    pub const fn decimal_mark(&self) -> char {
        self.language.decimal_mark()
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

msgid "Invite"
msgstr "Einladen"

msgctxt "room list"
msgid "Invite"
msgstr "Einladung"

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
    fn a_text_can_mean_something_else_in_one_place() {
        let texts = german();
        assert_eq!(texts.find("Invite"), Some("Einladen"));
        assert_eq!(texts.find_in("room list", "Invite"), Some("Einladung"));
        assert_eq!(texts.find_in("room list", "Leave room"), Some("Raum verlassen"));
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
