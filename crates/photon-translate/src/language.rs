//! The languages there are models for, and telling which one a text is in.

use whatlang::Lang;

use crate::models::pairs;

/// The code of English, which every model reads or writes.
pub const ENGLISH: &str = "en";

/// A language, by the code its models have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Language {
    pub code: &'static str,
    /// Its name in English.
    pub name: &'static str,
}

const fn language(code: &'static str, name: &'static str) -> Language {
    Language { code, name }
}

/// In the order of their names.
const ALL: [Language; 59] = [
    language("af", "Afrikaans"),
    language("sq", "Albanian"),
    language("ar", "Arabic"),
    language("az", "Azerbaijani"),
    language("eu", "Basque"),
    language("be", "Belarusian"),
    language("bn", "Bengali"),
    language("bs", "Bosnian"),
    language("hbs", "Bosnian, Croatian or Serbian"),
    language("bg", "Bulgarian"),
    language("ca", "Catalan"),
    language("zh", "Chinese (simplified)"),
    language("zh_hant", "Chinese (traditional)"),
    language("hr", "Croatian"),
    language("cs", "Czech"),
    language("da", "Danish"),
    language("nl", "Dutch"),
    language("en", "English"),
    language("et", "Estonian"),
    language("fi", "Finnish"),
    language("fr", "French"),
    language("gl", "Galician"),
    language("de", "German"),
    language("el", "Greek"),
    language("gu", "Gujarati"),
    language("he", "Hebrew"),
    language("hi", "Hindi"),
    language("hu", "Hungarian"),
    language("is", "Icelandic"),
    language("id", "Indonesian"),
    language("it", "Italian"),
    language("ja", "Japanese"),
    language("kn", "Kannada"),
    language("ko", "Korean"),
    language("lv", "Latvian"),
    language("lt", "Lithuanian"),
    language("ms", "Malay"),
    language("ml", "Malayalam"),
    language("mr", "Marathi"),
    language("nb", "Norwegian"),
    language("fa", "Persian"),
    language("pl", "Polish"),
    language("pt", "Portuguese"),
    language("ro", "Romanian"),
    language("ru", "Russian"),
    language("sr", "Serbian"),
    language("sk", "Slovak"),
    language("sl", "Slovenian"),
    language("es", "Spanish"),
    language("sv", "Swedish"),
    language("tl", "Tagalog"),
    language("ta", "Tamil"),
    language("te", "Telugu"),
    language("th", "Thai"),
    language("tr", "Turkish"),
    language("uk", "Ukrainian"),
    language("ur", "Urdu"),
    language("ug", "Uyghur"),
    language("vi", "Vietnamese"),
];

/// Those a text can be translated from, in the order of their names.
#[must_use]
pub fn languages_read() -> Vec<Language> {
    known(|code| pairs().iter().any(|pair| pair.from == code))
}

/// Those a text can be translated into, in the order of their names.
#[must_use]
pub fn languages_written() -> Vec<Language> {
    known(|code| pairs().iter().any(|pair| pair.into == code))
}

fn known(has_model: impl Fn(&str) -> bool) -> Vec<Language> {
    let all = ALL.into_iter();
    all.filter(|language| has_model(language.code)).collect()
}

/// The code of the language `text` seems to be in; `None` when there is no telling, or no
/// model for it. A few words tell little, so then `more` of the same person's words help.
#[must_use]
pub fn guess(text: &str, more: &str) -> Option<&'static str> {
    let text = words(text);
    let alone = whatlang::detect(&text)?;
    let told = if alone.is_reliable() {
        alone.lang()
    } else {
        whatlang::detect_lang(&format!("{text} {}", words(more)))?
    };
    code_of(told)
}

/// `text` without addresses and names of people, which are in no language.
fn words(text: &str) -> String {
    let words = text.split_whitespace();
    let words = words.filter(|word| !word.contains("://") && !word.starts_with('@'));
    words.collect::<Vec<_>>().join(" ")
}

const fn code_of(lang: Lang) -> Option<&'static str> {
    Some(match lang {
        Lang::Afr => "af",
        Lang::Ara => "ar",
        Lang::Bel => "be",
        Lang::Bul => "bg",
        Lang::Ben => "bn",
        Lang::Cat => "ca",
        Lang::Ces => "cs",
        Lang::Dan => "da",
        Lang::Deu => "de",
        Lang::Ell => "el",
        Lang::Eng => "en",
        Lang::Spa => "es",
        Lang::Est => "et",
        Lang::Pes => "fa",
        Lang::Fin => "fi",
        Lang::Fra => "fr",
        Lang::Guj => "gu",
        Lang::Hrv | Lang::Srp => "hbs",
        Lang::Heb => "he",
        Lang::Hin => "hi",
        Lang::Hun => "hu",
        Lang::Ind => "id",
        Lang::Ita => "it",
        Lang::Jpn => "ja",
        Lang::Kan => "kn",
        Lang::Kor => "ko",
        Lang::Lit => "lt",
        Lang::Lav => "lv",
        Lang::Mal => "ml",
        Lang::Mar => "mr",
        Lang::Nob => "nb",
        Lang::Nld => "nl",
        Lang::Pol => "pl",
        Lang::Por => "pt",
        Lang::Ron => "ro",
        Lang::Rus => "ru",
        Lang::Slk => "sk",
        Lang::Slv => "sl",
        Lang::Swe => "sv",
        Lang::Tam => "ta",
        Lang::Tel => "te",
        Lang::Tha => "th",
        Lang::Tgl => "tl",
        Lang::Tur => "tr",
        Lang::Ukr => "uk",
        Lang::Urd => "ur",
        Lang::Vie => "vi",
        Lang::Cmn => "zh",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::route;

    #[test]
    fn every_model_has_a_named_language_and_every_name_a_model() {
        for pair in pairs() {
            for code in [pair.from, pair.into] {
                assert!(ALL.iter().any(|language| language.code == code), "{code}");
            }
        }
        for Language { code, name } in ALL {
            assert!(code == ENGLISH || !(route(code, ENGLISH).is_empty() && route(ENGLISH, code).is_empty()), "{name}");
        }
        assert!(ALL.is_sorted_by_key(|language| language.name));
    }

    #[test]
    fn a_sentence_is_told_by_its_words() {
        for (text, code) in [
            ("Ich komme heute Abend etwas später, weil der Zug Verspätung hat.", "de"),
            ("Est-ce que tu viens manger avec nous demain soir ?", "fr"),
            ("明日の午後、一緒に映画を見に行きませんか？", "ja"),
            ("Shall we go and see a film together tomorrow afternoon?", "en"),
            ("Завтра я приеду немного позже, чем обычно.", "ru"),
        ] {
            assert_eq!(guess(text, ""), Some(code), "{text}");
        }
        assert_eq!(guess("https://example.org/that @ada:example.org 🎉", ""), None);
    }

    #[test]
    fn a_few_words_are_told_by_the_others_of_the_same_person() {
        let more = "Ich komme heute Abend etwas später. Könnt ihr schon ohne mich anfangen?";
        assert_ne!(guess("Guten Morgen", ""), Some("de"));
        assert_eq!(guess("Guten Morgen", more), Some("de"));
    }
}
