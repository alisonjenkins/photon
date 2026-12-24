//! Drafts kept between launches: bringing them back once signed in, and having the core keep
//! them a moment after each change and as the window closes.

use std::time::Duration;

use iced::Subscription;
use iced::Task;
use photon_api::PhotonCore;
use photon_api::frontend::ComposerView;

use super::Held;
use super::Message;
use super::Shell;

/// How long after a change the drafts are kept, so that writing a message is one write each
/// while and not one for each letter.
const KEEP_AFTER: Duration = Duration::from_secs(2);

/// Drafts kept between launches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeptDraftsMsg {
    /// The drafts of the last launch are back.
    Read,
    /// It is time to keep the drafts as they are.
    Due,
}

impl<C: PhotonCore> Shell<C> {
    pub(super) fn kept_drafts(&mut self, message: KeptDraftsMsg) -> Task<Message> {
        match message {
            KeptDraftsMsg::Read => {
                if let Some(draft) = self.gui.composer_area().draft().cloned() {
                    let shown = self.core.draft(&draft);
                    self.gui.composer_area().show_draft(&draft, &shown);
                    self.show_reply_of(&draft);
                }
                self.refresh();
                Task::none()
            }
            KeptDraftsMsg::Due => {
                self.drafts_changed = false;
                self.keep_drafts()
            }
        }
    }

    /// Bring back the drafts of the last launch.
    pub(super) fn read_kept_drafts(&self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        Task::perform(self.core.read_kept_drafts(session), |()| {
            Message::KeptDrafts(KeptDraftsMsg::Read)
        })
    }

    /// Keep the drafts as they are. While a sent message is being edited the field holds that
    /// message, which is not a draft: what was kept before stays.
    pub(super) fn keep_drafts(&mut self) -> Task<Message> {
        if self.gui.composer_area().editing().is_some() {
            return Task::none();
        }
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        self.core
            .keep_drafts(session)
            .map_or_else(Task::none, |keeping| Task::future(keeping).discard())
    }

    /// Wakes the shell once after a draft changed, and not at all otherwise.
    pub(super) fn drafts_due(&self) -> Subscription<Message> {
        if self.drafts_changed {
            iced::time::every(KEEP_AFTER).map(|_| Message::KeptDrafts(KeptDraftsMsg::Due))
        } else {
            Subscription::none()
        }
    }

    /// Keep the drafts, then close the window and end the app.
    pub(super) fn quit(&mut self) -> Task<Message> {
        tracing::info!("closing the window");
        self.keep_drafts().chain(iced::exit())
    }
}
