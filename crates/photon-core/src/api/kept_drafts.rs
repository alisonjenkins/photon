//! [`KeptDraftsApi`](photon_api) for [`Core`].

use std::sync::Arc;
use std::time::Duration;

use futures_util::future::Either;
use futures_util::future::select;
use photon_api::DraftId;
use photon_api::Observable;
use photon_api::kept_drafts::DraftedRooms;
use photon_api::kept_drafts::KeptDraftsApi;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use tracing::Instrument;

use crate::Core;
use crate::client_port::DraftsPort;
use crate::kept_drafts;
use crate::kept_drafts::KeptDraft;
use crate::runtime::sleep;

/// The longest a write may take. The app waits for the last one before it ends, so a store
/// that hangs must not hold the window open.
const WRITE_LIMIT: Duration = Duration::from_secs(3);

impl<P> Core<P> {
    /// Say which rooms hold a draft, after one changed.
    pub(crate) fn mark_drafted_rooms(&self) {
        self.kept_drafts.mark(self.drafts.rooms());
    }

    /// The account signed out: its drafts are not the next one's.
    pub(crate) fn forget_drafts(&self) {
        for id in self.drafts.clear_messages() {
            self.mentions.forget(&id);
        }
        self.replies.clear();
        self.kept_drafts.forget();
        self.scheduled.forget();
    }
}

impl<P: DraftsPort> KeptDraftsApi for Core<P> {
    fn drafted_rooms(&self) -> &Observable<DraftedRooms> {
        self.kept_drafts.rooms()
    }

    fn keep_drafts(&self, _: &Session<SignedIn>) -> Option<BoxFuture<()>> {
        let drafts = self
            .drafts
            .messages()
            .into_iter()
            .filter_map(|(id, text)| {
                KeptDraft::new(&id, &text, self.replies.get(&id), self.mentions.picks(&id))
            })
            .collect();
        let drafts = kept_drafts::written(drafts);
        let turn = self.kept_drafts.take(drafts.as_ref())?;
        let shared = Arc::clone(&self.kept_drafts);
        let write = self.port.keep_drafts(drafts);
        Some(Box::pin(
            async move {
                let writing = shared.writing.lock().await;
                // While it waited, newer drafts were taken to be written, or the account signed
                // out and these are not the next one's.
                if shared.turn() != turn {
                    return;
                }
                let limit = std::pin::pin!(sleep(WRITE_LIMIT));
                let written = select(write, limit).await;
                drop(writing);
                match written {
                    Either::Left((Ok(()), _)) => return,
                    Either::Left((Err(error), _)) => {
                        tracing::warn!(%error, cause = ?std::error::Error::source(&error), "drafts not kept");
                    }
                    Either::Right(_) => tracing::warn!("drafts not kept in time"),
                }
                shared.not_kept(turn);
            }
            .instrument(tracing::info_span!("drafts.keep")),
        ))
    }

    fn read_kept_drafts(&self, _: &Session<SignedIn>) -> BoxFuture<()> {
        let shared = Arc::clone(&self.kept_drafts);
        let turn = shared.turn();
        let reading = self.port.kept_drafts();
        let drafts = Arc::clone(&self.drafts);
        let replies = Arc::clone(&self.replies);
        let mentions = Arc::clone(&self.mentions);
        Box::pin(
            async move {
                let kept = reading.await.unwrap_or_else(|error| {
                    tracing::warn!(%error, cause = ?std::error::Error::source(&error), "kept drafts not read");
                    None
                });
                if !shared.was_read(turn, kept.clone()) {
                    return;
                }
                let kept = kept.as_deref().map(kept_drafts::read).unwrap_or_default();
                tracing::info!(drafts = kept.len(), "kept drafts read");
                for draft in kept {
                    let id: DraftId = draft.id();
                    if !drafts.bring_back(&id, &draft.text) {
                        continue;
                    }
                    mentions.bring_back(&id, draft.people());
                    if let Some(reply) = draft.reply() {
                        replies.set(&id, reply);
                    }
                }
                shared.mark(drafts.rooms());
            }
            .instrument(tracing::info_span!("drafts.read_kept")),
        )
    }
}
