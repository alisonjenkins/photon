//! [`HiddenWordsApi`](photon_api) for [`Core`].

use photon_api::EventId;
use photon_api::hidden_words::HiddenWordsApi;

use crate::Core;
use crate::hidden_words::HiddenWords;

impl<P> HiddenWordsApi for Core<P> {
    fn uncover(&self, event: &EventId) {
        self.timeline.uncover(event);
        self.thread.uncover(event);
        self.kept_thread.uncover(event);
        self.kept_room.uncover(event);
    }
}

impl<P> Core<P> {
    /// Hide messages with `words` from now on.
    pub(crate) fn hide_words(&self, words: &HiddenWords) {
        self.timeline.hide_words(words);
        self.thread.hide_words(words);
        self.kept_thread.hide_words(words);
        self.kept_room.hide_words(words);
    }
}
