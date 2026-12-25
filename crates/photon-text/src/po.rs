//! Reads the part of gettext's `.po` files that Photon's translations use.

/// One text of the file.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Where it is shown, when the same English is something else in other places.
    pub context: Option<String>,
    /// The English it is looked up by.
    pub english: String,
    /// The English for several things, when the text is about a number of them.
    pub english_plural: Option<String>,
    /// Its translation, or one for each form of a text about a number.
    pub translated: Vec<String>,
    /// Marked `fuzzy`: a tool guessed it, or its English has changed since.
    pub unsure: bool,
}

impl Entry {
    /// Whether it can be shown: a real text, translated whole, and nobody marked it unsure.
    pub fn is_ready(&self) -> bool {
        !self.unsure
            && !self.english.is_empty()
            && !self.translated.is_empty()
            && self.translated.iter().all(|text| !text.is_empty())
    }
}

/// Which text the quoted lines that follow belong to.
#[derive(Clone, Copy)]
enum Part {
    None,
    Context,
    English,
    Plural,
    Translated,
}

/// Every text in `file`, the first one being the file's own header. Lines that are no part of
/// a text, such as comments and texts no longer used (`#~`), are passed over.
pub fn entries(file: &str) -> Vec<Entry> {
    let mut entries = Vec::new();
    let mut entry = Entry::default();
    let mut part = Part::None;
    let mut unsure = false;
    for line in file.lines().map(str::trim) {
        if let Some(flags) = line.strip_prefix("#,") {
            unsure |= flags.split(',').any(|flag| flag.trim() == "fuzzy");
            continue;
        }
        let keyword = line.split([' ', '[', '"']).next().unwrap_or_default();
        match keyword {
            "msgctxt" | "msgid" => {
                // A context comes before the English of the same text.
                if !matches!(part, Part::None | Part::Context) {
                    entries.push(std::mem::take(&mut entry));
                }
                entry.unsure |= std::mem::take(&mut unsure);
                part = if keyword == "msgid" {
                    Part::English
                } else {
                    entry.context = Some(String::new());
                    Part::Context
                };
            }
            "msgid_plural" => {
                entry.english_plural = Some(String::new());
                part = Part::Plural;
            }
            "msgstr" => {
                entry.translated.push(String::new());
                part = Part::Translated;
            }
            _ if line.starts_with('"') => {}
            _ => continue,
        }
        let Some(text) = quoted(line) else {
            continue;
        };
        match part {
            Part::None => {}
            Part::Context => entry.context.get_or_insert_default().push_str(&text),
            Part::English => entry.english.push_str(&text),
            Part::Plural => entry.english_plural.get_or_insert_default().push_str(&text),
            Part::Translated => {
                if let Some(last) = entry.translated.last_mut() {
                    last.push_str(&text);
                }
            }
        }
    }
    if !matches!(part, Part::None) {
        entries.push(entry);
    }
    entries
}

/// The text between the quotes of `line`.
fn quoted(line: &str) -> Option<String> {
    let (_, text) = line.split_once('"')?;
    let mut read = String::with_capacity(text.len());
    let mut chars = text.strip_suffix('"')?.chars();
    while let Some(char) = chars.next() {
        if char != '\\' {
            read.push(char);
            continue;
        }
        match chars.next()? {
            'n' => read.push('\n'),
            't' => read.push('\t'),
            other => read.push(other),
        }
    }
    Some(read)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_may_go_over_several_lines_and_hold_escapes() {
        let file = "msgid \"\"\n\"Say \\\"hi\\\"\\n\"\n\"now\"\nmsgstr \"Sag „hallo“\"";
        let read = entries(file);
        assert_eq!(read.len(), 1);
        assert_eq!(
            read.first().map(|entry| entry.english.as_str()),
            Some("Say \"hi\"\nnow")
        );
        assert!(read.iter().all(Entry::is_ready));
    }

    #[test]
    fn unsure_counts_for_the_next_text_only() {
        let file = "#, c-format, fuzzy\nmsgid \"A\"\nmsgstr \"a\"\nmsgid \"B\"\nmsgstr \"b\"";
        let unsure: Vec<bool> = entries(file).iter().map(|entry| entry.unsure).collect();
        assert_eq!(unsure, [true, false]);
    }

    #[test]
    fn a_context_belongs_to_the_text_after_it() {
        let file = "msgid \"A\"\nmsgstr \"a\"\n\nmsgctxt \"list\"\nmsgid \"B\"\nmsgstr \"b\"";
        let contexts: Vec<_> = entries(file).into_iter().map(|entry| entry.context).collect();
        assert_eq!(contexts, [None, Some("list".to_owned())]);
    }

    #[test]
    fn a_text_half_translated_is_not_ready() {
        let file = "msgid \"One\"\nmsgid_plural \"{n}\"\nmsgstr[0] \"Eins\"\nmsgstr[1] \"\"";
        assert!(!entries(file).iter().any(Entry::is_ready));
    }

    #[test]
    fn texts_no_longer_used_are_passed_over() {
        let file = "msgid \"A\"\nmsgstr \"a\"\n\n#~ msgid \"Old\"\n#~ msgstr \"Alt\"";
        assert_eq!(entries(file).len(), 1);
    }
}

/// Checks of the translations themselves, so a slip in one fails here and not on a screen.
#[cfg(test)]
mod translations {
    use std::collections::BTreeSet;

    use super::*;
    use crate::Language;

    const FILES: [(Language, &str); 1] = [(Language::German, include_str!("../po/de.po"))];

    /// The names between braces in `text`.
    fn places(text: &str) -> BTreeSet<&str> {
        text.split('{')
            .skip(1)
            .filter_map(|after| after.split_once('}'))
            .map(|(name, _)| name)
            .collect()
    }

    fn texts() -> impl Iterator<Item = (Language, Entry)> {
        FILES.into_iter().flat_map(|(language, file)| {
            let texts = entries(file).into_iter().skip(1);
            texts.map(move |entry| (language, entry))
        })
    }

    #[test]
    fn a_translation_has_the_places_of_its_english() {
        for (language, entry) in texts().filter(|(_, entry)| entry.is_ready()) {
            let english = entry.english_plural.as_ref().unwrap_or(&entry.english);
            let last = entry.translated.last().map(String::as_str);
            assert_eq!(
                last.map(places),
                Some(places(english)),
                "{language:?}: {}",
                entry.english
            );
        }
    }

    #[test]
    fn a_text_about_a_number_has_every_form_its_language_needs() {
        for (language, entry) in texts() {
            let forms = if entry.english_plural.is_some() {
                language.forms()
            } else {
                1
            };
            assert_eq!(
                entry.translated.len(),
                forms,
                "{language:?}: {}",
                entry.english
            );
        }
    }

    #[test]
    fn no_text_is_translated_twice() {
        let mut seen = BTreeSet::new();
        for (language, entry) in texts() {
            let new = seen.insert((language.code(), entry.context, entry.english.clone()));
            assert!(new, "{language:?}: {}", entry.english);
        }
    }
}
