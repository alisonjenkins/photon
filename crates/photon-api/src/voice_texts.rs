//! Writing out a voice message as text, on this computer (spec 021 M6).

use std::collections::HashMap;
use std::sync::Arc;

use crate::media::MediaKey;
use crate::observable::Observable;
use crate::session::BoxFuture;

/// How the text of a voice message is doing.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum VoiceText {
    /// The speech model is not on this computer yet. The user has to agree to fetch so many
    /// bytes, with [`VoiceTextsApi::write_out_voice`].
    NeedsModel { bytes: u64 },
    /// The model is on its way: so many percent of it are here.
    Fetching { percent: u8 },
    /// It is being written. These are the words so far.
    Writing(Arc<str>),
    /// All of its words; none when nothing was understood.
    Written(Arc<str>),
    /// It could not be written, for this reason. Asking again tries again.
    Failed { reason: Arc<str> },
}

/// The texts of voice messages, for as long as the account is signed in or until each is hidden.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VoiceTextsVm {
    /// Voice messages can be written out here.
    pub offered: bool,
    pub texts: HashMap<MediaKey, VoiceText>,
}

/// Writes out voice messages.
pub trait VoiceTextsApi: Sized {
    fn voice_texts(&self) -> &Observable<VoiceTextsVm>;

    /// Write out the voice message `key`. Without the speech model this only says so, unless
    /// `fetch` allows fetching it. The future ends once the message is being written or that
    /// has failed.
    fn write_out_voice(&self, key: &MediaKey, fetch: bool) -> BoxFuture<()>;

    /// Hide the text of `key`, and stop writing it.
    fn hide_voice_text(&self, key: &MediaKey);
}
