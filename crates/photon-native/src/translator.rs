//! Translates messages (spec 021 B68), with the models kept in the user's data folder.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use photon_platform::captions::ModelPart;
use photon_platform::captions::PartWriter;
use photon_platform::translator::KeptLanguages;
use photon_platform::translator::KnownLanguage;
use photon_platform::translator::Translator;
use photon_translate::ENGLISH;
use photon_translate::Language;
use photon_translate::ModelFile;
use photon_translate::languages_read;
use photon_translate::guess;
use photon_translate::languages_written;
use photon_translate::route;
use photon_translate::translate;

use crate::model_file;
use crate::model_file::Part;
use crate::model_file::is_here;

/// Translates with the models in one folder. They are read for each text and let go again.
#[derive(Debug)]
pub struct ModelTranslator {
    dir: PathBuf,
}

impl ModelTranslator {
    /// The models are kept in `dir`, which is made when the first is fetched.
    #[must_use]
    pub const fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// With the models in the user's data folder; `None` where there is none.
    #[must_use]
    pub fn for_user() -> Option<Self> {
        let data = dirs::data_dir()?;
        let ours = data.join(photon_types::product::DATA_DIR_NAME);
        Some(Self::new(ours.join("translate")))
    }
}

fn known(languages: Vec<Language>) -> Vec<KnownLanguage> {
    let languages = languages.into_iter();
    languages
        .map(|Language { code, name }| KnownLanguage {
            code: code.into(),
            name: name.into(),
        })
        .collect()
}

/// The code the models have for `locale`, such as `en` for `en_GB`.
fn code_of(locale: &str) -> &str {
    match locale {
        "zh_TW" | "zh_HK" | "zh_MO" => "zh_hant",
        "no" | "nn" | "nn_NO" | "no_NO" => "nb",
        _ => locale.split('_').next().unwrap_or(locale),
    }
}

fn files(from: &str, into: &str) -> impl Iterator<Item = &'static ModelFile> {
    route(from, into).into_iter().flat_map(|pair| &pair.files)
}

impl Translator for ModelTranslator {
    fn languages_read(&self) -> Vec<KnownLanguage> {
        known(languages_read())
    }

    fn languages_written(&self) -> Vec<KnownLanguage> {
        known(languages_written())
    }

    fn own_language(&self) -> Option<Arc<str>> {
        crate::dictionaries::desktop_language().map(|locale| code_of(&locale).into())
    }

    fn guess(&self, text: &str, more: &str) -> Option<Arc<str>> {
        guess(text, more).map(Arc::from)
    }

    fn missing(&self, from: &str, into: &str) -> Vec<ModelPart> {
        files(from, into)
            .filter(|file| !is_here(&self.dir, &file.name(), file.bytes))
            .map(|file| ModelPart {
                name: file.name(),
                url: file.url(),
                bytes: file.bytes,
            })
            .collect()
    }

    fn begin(&self, part: &ModelPart) -> Result<Box<dyn PartWriter>, String> {
        let file = photon_translate::file(&part.name)
            .ok_or_else(|| format!("{} is no part of a model", part.name))?;
        Ok(Box::new(Part::new(&self.dir, &part.name, file.bytes, file.sha256)?))
    }

    fn kept(&self) -> KeptLanguages {
        let here = |from: &str, into: &str| {
            let model = files(from, into).next();
            model.is_some_and(|file| is_here(&self.dir, &file.name(), file.bytes))
        };
        let mut languages = languages_read();
        languages.extend(languages_written());
        languages.sort_unstable_by_key(|language| language.name);
        languages.dedup();
        languages.retain(|it| it.code != ENGLISH && (here(it.code, ENGLISH) || here(ENGLISH, it.code)));
        KeptLanguages {
            names: languages.into_iter().map(|language| language.name.into()).collect(),
            bytes: model_file::kept_bytes(&self.dir),
        }
    }

    fn forget(&self) -> Result<(), String> {
        model_file::forget(&self.dir)
    }

    fn translate(
        &self,
        from: &str,
        into: &str,
        text: &str,
        wanted: &(dyn Fn() -> bool + Sync),
    ) -> Result<String, String> {
        let start = Instant::now();
        let read = |file: &ModelFile| fs::read(self.dir.join(file.name()));
        let said = translate(&route(from, into), text, &read, wanted)
            .map_err(|error| error.to_string())?;
        tracing::info!(from, into, took = ?start.elapsed(), "translated a message");
        Ok(said)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test that panics is a failing test")]
mod tests {
    use super::*;

    #[test]
    fn everything_on_the_way_through_english_is_missing_at_first() {
        let dir = tempfile::tempdir().unwrap();
        let translator = ModelTranslator::new(dir.path().join("translate"));
        let names: Vec<_> = translator.missing("de", "fr").into_iter().map(|part| part.name).collect();
        assert!(names.contains(&"de-en.model.gz".to_owned()), "{names:?}");
        assert!(names.contains(&"en-fr.model.gz".to_owned()), "{names:?}");
        assert!(translator.missing("de", "de").is_empty());
    }

    #[test]
    fn only_parts_of_the_models_are_taken() {
        let dir = tempfile::tempdir().unwrap();
        let translator = ModelTranslator::new(dir.path().join("translate"));
        for part in translator.missing("de", "en") {
            assert!(translator.begin(&part).is_ok());
        }
        let other = ModelPart {
            name: "../other".to_owned(),
            url: String::new(),
            bytes: 1,
        };
        assert!(translator.begin(&other).is_err());
        assert!(translator.translate("de", "en", "Hallo", &|| true).is_err(), "nothing was fetched");
    }

    #[test]
    fn the_desktops_language_is_one_of_the_models() {
        let all = languages_written();
        for (locale, code) in [("en_GB", "en"), ("de", "de"), ("zh_TW", "zh_hant"), ("nn_NO", "nb")] {
            assert_eq!(code_of(locale), code);
            assert!(all.iter().any(|language| language.code == code), "{code}");
        }
    }
}
