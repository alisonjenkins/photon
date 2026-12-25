//! Translating text on this computer.

use std::sync::Arc;

use crate::captions::ModelPart;
use crate::captions::PartWriter;

/// A language a [`Translator`] knows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownLanguage {
    /// What the translator calls it, such as `de`.
    pub code: Arc<str>,
    /// Its name in English.
    pub name: Arc<str>,
}

/// The models that are on this computer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeptLanguages {
    /// The languages they are for besides English, by their names in English.
    pub names: Vec<Arc<str>>,
    pub bytes: u64,
}

/// Translates text, with models it keeps on this computer.
pub trait Translator: Send + Sync {
    /// The languages it translates from, in the order of their names.
    fn languages_read(&self) -> Vec<KnownLanguage>;

    /// Those it translates into, in the order of their names.
    fn languages_written(&self) -> Vec<KnownLanguage>;

    /// The code of the desktop's language, where it knows that.
    fn own_language(&self) -> Option<Arc<str>>;

    /// The code of the language `text` seems to be in, if it can tell. `more` is what the same
    /// person wrote besides.
    fn guess(&self, text: &str, more: &str) -> Option<Arc<str>>;

    /// What is not on this computer yet of the models `from` one language `into` another.
    fn missing(&self, from: &str, into: &str) -> Vec<ModelPart>;

    /// Makes room for `part`.
    ///
    /// # Errors
    /// The reason, in words for the user, when it cannot be kept here.
    fn begin(&self, part: &ModelPart) -> Result<Box<dyn PartWriter>, String>;

    /// The models that are here.
    fn kept(&self) -> KeptLanguages;

    /// Deletes them all.
    ///
    /// # Errors
    /// The reason, in words for the user, when some are still here.
    fn forget(&self) -> Result<(), String>;

    /// `text` in the language `into`. Takes a while, so not on the thread that draws. It gives up
    /// soon after `wanted` says no.
    ///
    /// # Errors
    /// The reason, in words for the user, when it could not be translated.
    fn translate(
        &self,
        from: &str,
        into: &str,
        text: &str,
        wanted: &(dyn Fn() -> bool + Sync),
    ) -> Result<String, String>;
}
