//! A translator that only says what it was asked.

use std::sync::Arc;

use super::FakeCaptioner;
use crate::captions::Captioner as _;
use crate::captions::ModelPart;
use crate::captions::PartWriter;
use crate::translator::KeptLanguages;
use crate::translator::KnownLanguage;
use crate::translator::Translator;

/// A [`Translator`] for tests.
///
/// It knows English, French and German, tells them by their
/// greetings, and puts "Hallo" into English as "(de-en) Hallo". "Moin" it takes for German only
/// when nothing else tells.
#[derive(Debug, Clone, Default)]
pub struct FakeTranslator {
    files: FakeCaptioner,
}

impl FakeTranslator {
    /// One without its languages, which are a file of `bytes` bytes.
    #[must_use]
    pub fn without_model(bytes: u64) -> Self {
        Self {
            files: FakeCaptioner::without_model(bytes),
        }
    }
}

fn known() -> Vec<KnownLanguage> {
    [("en", "English"), ("fr", "French"), ("de", "German")]
        .map(|(code, name)| KnownLanguage {
            code: code.into(),
            name: name.into(),
        })
        .into()
}

impl Translator for FakeTranslator {
    fn languages_read(&self) -> Vec<KnownLanguage> {
        known()
    }

    fn languages_written(&self) -> Vec<KnownLanguage> {
        known()
    }

    fn own_language(&self) -> Option<Arc<str>> {
        Some("en".into())
    }

    fn guess(&self, text: &str, more: &str) -> Option<Arc<str>> {
        let greetings = [("Hallo", "de"), ("Hello", "en"), ("Bonjour", "fr")];
        let told = [text, more].into_iter().find_map(|text| {
            let mut greetings = greetings.into_iter();
            greetings.find_map(|(greeting, code)| text.contains(greeting).then(|| code.into()))
        });
        told.or_else(|| text.contains("Moin").then(|| "de".into()))
    }

    fn missing(&self, _: &str, _: &str) -> Vec<ModelPart> {
        self.files.missing()
    }

    fn begin(&self, part: &ModelPart) -> Result<Box<dyn PartWriter>, String> {
        self.files.begin(part)
    }

    fn kept(&self) -> KeptLanguages {
        let bytes = self.files.kept_bytes();
        let names = if bytes > 0 { vec!["German".into()] } else { Vec::new() };
        KeptLanguages { names, bytes }
    }

    fn forget(&self) -> Result<(), String> {
        self.files.forget()
    }

    fn translate(
        &self,
        from: &str,
        into: &str,
        text: &str,
        _wanted: &(dyn Fn() -> bool + Sync),
    ) -> Result<String, String> {
        if text.contains("unreadable") {
            return Err("the model gave up".to_owned());
        }
        Ok(format!("({from}-{into}) {text}"))
    }
}
