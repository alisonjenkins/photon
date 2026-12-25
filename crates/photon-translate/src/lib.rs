//! Translates text on this computer (spec 021 B68), with the models that Mozilla trains for
//! the translations of Firefox.
//!
//! A model goes one way between English and one other language, and is fetched when it is first
//! wanted. Between two other languages the text goes by way of English.
//! [`route`] says which models are needed, and [`translate`] uses them.

mod language;
mod models;
mod pieces;

use std::io::Read as _;

use flate2::read::GzDecoder;
use fxtranslate::engine::Engine;

pub use language::ENGLISH;
pub use language::Language;
pub use language::languages_read;
pub use language::guess;
pub use language::languages_written;
pub use models::Kind;
pub use models::ModelFile;
pub use models::Pair;
pub use models::file;
pub use models::route;

/// The longest text that is translated, in characters.
pub const LONGEST: usize = 20_000;

/// Why a text was not translated.
#[derive(Debug, thiserror::Error)]
pub enum TranslateError {
    #[error("the text is too long")]
    TooLong,
    #[error("there is no model between the two languages")]
    NoModel,
    #[error("{name} was not read: {reason}")]
    Unread { name: String, reason: String },
}

/// `text` as the models of `pairs`, one after the other, put it. `read` gives a file of a
/// model as it was fetched.
///
/// It takes about a tenth of a second for each model and as much for each sentence, so not on
/// the thread that draws.
///
/// # Errors
/// When there are no `pairs`, the text is too long, or a model cannot be read.
pub fn translate(
    pairs: &[&Pair],
    text: &str,
    read: &dyn Fn(&ModelFile) -> std::io::Result<Vec<u8>>,
) -> Result<String, TranslateError> {
    if pairs.is_empty() {
        return Err(TranslateError::NoModel);
    }
    if text.chars().nth(LONGEST).is_some() {
        return Err(TranslateError::TooLong);
    }
    pairs.iter().try_fold(text.to_owned(), |text, pair| {
        let engine = load(pair, read)?;
        // The model knows no lines and would run them together.
        let lines = text.split('\n').map(|line| {
            if line.trim().is_empty() {
                String::new()
            } else {
                pieces::whole(&engine.translate_long(line))
            }
        });
        Ok(lines.collect::<Vec<_>>().join("\n"))
    })
}

fn load(
    pair: &Pair,
    read: &dyn Fn(&ModelFile) -> std::io::Result<Vec<u8>>,
) -> Result<Engine, TranslateError> {
    let unread = |name: &str, reason: String| TranslateError::Unread {
        name: name.to_owned(),
        reason,
    };
    let unpacked = |file: &ModelFile| {
        let mut bytes = Vec::new();
        read(file)
            .and_then(|packed| GzDecoder::new(packed.as_slice()).read_to_end(&mut bytes))
            .map_err(|error| unread(&file.name(), error.to_string()))?;
        Ok(bytes)
    };
    let of = |kind| pair.file(kind).map(unpacked).transpose();
    let model = of(Kind::Model)?.ok_or(TranslateError::NoModel)?;
    let shared = of(Kind::Vocab)?;
    let from = of(Kind::FromVocab)?;
    let into = of(Kind::IntoVocab)?;
    let from = from.as_ref().or(shared.as_ref()).ok_or(TranslateError::NoModel)?;
    let into = into.as_ref().or(shared.as_ref()).ok_or(TranslateError::NoModel)?;
    let engine = Engine::from_bytes(&model, from, into)
        .map_err(|reason| unread(&format!("{}-{}", pair.from, pair.into), reason))?;
    Ok(match of(Kind::Shortlist)? {
        Some(shortlist) => engine.with_shortlist_bytes(&shortlist),
        None => engine,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test that panics is a failing test")]
mod tests {
    use super::*;

    #[test]
    fn what_cannot_be_translated_is_said() {
        let gone = |_: &ModelFile| Err(std::io::Error::other("gone"));
        assert!(matches!(translate(&[], "Hallo", &gone), Err(TranslateError::NoModel)));
        let pairs = route("de", ENGLISH);
        let long = "a".repeat(LONGEST + 1);
        assert!(matches!(translate(&pairs, &long, &gone), Err(TranslateError::TooLong)));
        let error = translate(&pairs, "Hallo", &gone).unwrap_err().to_string();
        assert_eq!(error, "de-en.model.gz was not read: gone");
    }

    #[test]
    fn a_damaged_model_is_an_error() {
        let noise = |_: &ModelFile| Ok(b"no gzip".to_vec());
        assert!(translate(&route("de", ENGLISH), "Hallo", &noise).is_err());
    }
}
