//! [`HiddenEmojiApi`](photon_api) for [`Core`].

use photon_api::hidden_emoji::HiddenEmojiApi;
use photon_api::media::MediaKey;

use crate::Core;
use crate::hidden_emoji::Covers;
use crate::hidden_emoji::HiddenEmoji;

impl<P> HiddenEmojiApi for Core<P> {
    fn hide_emoji(&self, picture: &MediaKey) {
        let mut hidden: HiddenEmoji = self.settings.value().unwrap_or_default();
        hidden.add(picture);
        self.keep_hidden_emoji(&hidden);
    }
}

impl<P> Core<P> {
    /// Hide the pictures of `hidden` from now on, and no others.
    pub(crate) fn keep_hidden_emoji(&self, hidden: &HiddenEmoji) {
        if let Err(error) = self.settings.set(hidden) {
            tracing::warn!(%error, "the emoji to hide are not kept for the next launch");
        }
        self.cover_emoji_as_chosen();
        self.privacy_page().show();
    }

    /// Show names for the emoji the settings say from now on, in what is shown already too.
    pub(crate) fn cover_emoji_as_chosen(&self) {
        let covers = Covers::chosen(&self.settings);
        self.timeline.cover_emoji(&covers);
        self.thread.cover_emoji(&covers);
        self.kept_thread.cover_emoji(&covers);
        self.kept_room.cover_emoji(&covers);
    }
}
