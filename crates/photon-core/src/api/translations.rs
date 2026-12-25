//! [`TranslationsApi`](photon_api) for [`Core`].

use std::sync::Arc;

use photon_api::EventId;
use photon_api::Observable;
use photon_api::session::BoxFuture;
use photon_api::timeline::RowKind;
use photon_api::timeline::TimelineRow;
use photon_api::translations::TranslationAsk;
use photon_api::translations::TranslationsApi;
use photon_api::translations::TranslationsVm;
use photon_platform::translator::Translator;
use tracing::Instrument as _;

use crate::Core;
use crate::client_port::CallsPort;
use crate::translations::words;

/// How many other messages of the sender help to tell the language.
const OTHERS: usize = 10;

impl<P> Core<P> {
    /// Offer to translate messages with `translator`.
    pub fn use_translator(&self, translator: Arc<dyn Translator>) {
        self.fetched_models
            .use_translator(Arc::clone(&translator), Arc::clone(&self.settings));
        self.translations.use_translator(translator, Arc::clone(&self.settings));
    }

    /// What the sender of `row` wrote besides, as far as it is loaded.
    fn others_of(&self, row: &TimelineRow) -> String {
        let timeline = self.timeline.vm().snapshot();
        let rows = timeline.rows.iter().rev();
        // What Photon itself says of a file or a change to the room is in English.
        let wrote = |other: &&TimelineRow| {
            other.kind == RowKind::Message && other.attachment.is_none() && other.poll.is_none()
        };
        let others = rows.filter(wrote);
        let others = others.filter(|other| other.sender_id == row.sender_id && other.id != row.id);
        others.take(OTHERS).map(words).collect::<Vec<_>>().join("\n")
    }
}

impl<P: CallsPort> TranslationsApi for Core<P> {
    fn translations(&self) -> &Observable<TranslationsVm> {
        self.translations.vm()
    }

    fn translate(&self, message: &EventId, ask: TranslationAsk) -> BoxFuture<()> {
        let nothing = || Box::pin(std::future::ready(()));
        let Some((_, row)) = self.row_of(message) else {
            tracing::debug!(%message, "nothing translated: the message is not on show");
            return nothing();
        };
        let more = self.others_of(&row);
        let Some(work) = self.translations.ask(message, &row, &more, ask) else {
            return nothing();
        };
        let fetcher = self.port.file_fetcher().map_err(|error| error.to_string());
        let translations = Arc::clone(&self.translations);
        Box::pin(
            translations
                .work(work, fetcher)
                .instrument(tracing::info_span!("message.translate")),
        )
    }

    fn hide_translation(&self, message: &EventId) {
        self.translations.hide(message);
    }
}
