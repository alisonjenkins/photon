//! Translating a message on this computer (spec 021 B68).

use std::collections::HashMap;
use std::sync::Arc;

use crate::ids::EventId;
use crate::observable::Observable;
use crate::session::BoxFuture;

/// A language a message can be in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Language {
    /// By which [`TranslationsApi::translate`] is asked for it, such as `de`.
    pub code: Arc<str>,
    /// Its name in English.
    pub name: Arc<str>,
}

/// How the translation of a message is doing.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TranslationState {
    /// There is no telling which language the message is in: the user has to say.
    WhichLanguage,
    /// The message is in the user's language already, as far as can be told.
    Same,
    /// The languages are not on this computer yet. The user has to agree to fetch so many
    /// bytes, with [`TranslationAsk::fetch`].
    NeedsModel { bytes: u64 },
    /// They are on their way: so many percent are here.
    Fetching { percent: u8 },
    Working,
    /// The message in the other language.
    Done(Arc<str>),
    /// It could not be translated, for this reason. Asking again tries again.
    Failed { reason: Arc<str> },
}

/// The translation of one message.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Translation {
    /// The code of the language it is in, as guessed or as the user said.
    pub from: Option<Arc<str>>,
    /// The code of the language it is put into.
    pub into: Arc<str>,
    pub state: TranslationState,
}

/// The translations, each for as long as the account is signed in or until it is hidden.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TranslationsVm {
    /// What messages can be translated from, in the order of their names. Empty where nothing
    /// can be translated.
    pub from: Arc<[Language]>,
    /// What they can be translated into.
    pub into: Arc<[Language]>,
    pub messages: HashMap<EventId, Translation>,
}

/// What the user asks of a translation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TranslationAsk {
    /// The language the message is in. Without it, it is the one said before, or guessed.
    pub from: Option<Arc<str>>,
    /// The language to put it into, which is then kept for every message after it. Without it,
    /// it is the one kept.
    pub into: Option<Arc<str>>,
    /// Languages that are not on this computer may be fetched.
    pub fetch: bool,
}

/// Translates messages.
pub trait TranslationsApi: Sized {
    fn translations(&self) -> &Observable<TranslationsVm>;

    /// Translate `message`, which has to be on show. The future ends once that is done or has
    /// failed, or waits for the user.
    fn translate(&self, message: &EventId, ask: TranslationAsk) -> BoxFuture<()>;

    /// Hide the translation of `message`, and stop working on it.
    fn hide_translation(&self, message: &EventId);
}
