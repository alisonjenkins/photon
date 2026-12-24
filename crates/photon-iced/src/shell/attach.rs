//! Attaching to the open draft: files from the desktop's chooser, and a pasted picture, kept on
//! the draft until it is sent or removed.

use iced::Task;
use photon_api::DraftId;
use photon_api::PhotonCore;
use photon_api::frontend::ComposerView;

use super::Held;
use super::Message;
use super::Shell;
use crate::attach::Pasted;
use crate::composer::ComposerMsg;
use crate::composer::FIELD_ID;
use crate::send_files::SendFilesMsg;

impl<C: PhotonCore> Shell<C> {
    /// Open the file chooser for the open room, unless it is open already.
    pub(super) fn choose_file(&mut self) -> Task<Message> {
        if !matches!(self.session, Held::SignedIn(_))
            || self.gui.composer_area().draft().is_none()
        {
            return Task::none();
        }
        self.attachments
            .choose_many()
            .map_or_else(Task::none, |choose| {
                tracing::info!("opening the file chooser");
                Task::perform(choose, |chosen| {
                    Message::SendFiles(SendFilesMsg::Chosen(chosen))
                })
            })
    }

    /// Ctrl+V: read the clipboard for a picture, unless a read is running.
    pub(super) fn paste(&mut self) -> Task<Message> {
        self.attachments.read().map_or_else(Task::none, |read| {
            Task::perform(read, |pasted| Message::Composer(ComposerMsg::Pasted(pasted)))
        })
    }

    /// Make a pasted picture the shown draft's attachment.
    pub(super) fn pasted(&mut self, pasted: Pasted) -> Task<Message> {
        self.attachments.read_ended();
        let attachment = match pasted {
            Ok(Some(attachment)) => attachment,
            // The field already pasted any text; files wait on a card.
            Ok(None) => {
                return Task::perform(self.attachments.copied(), |found| {
                    Message::SendFiles(SendFilesMsg::Found(found))
                });
            }
            Err(why) => {
                tracing::warn!(%why, "the pasted picture was not attached");
                self.gui.composer_area().fail(why);
                return Task::none();
            }
        };
        let Some(draft) = self.gui.composer_area().draft().cloned() else {
            return Task::none();
        };
        tracing::info!(bytes = attachment.bytes.len(), "picture pasted");
        let shown = self.core.attach(&draft, attachment);
        self.gui.composer_area().show_draft(&draft, &shown);
        Task::none()
    }

    /// The Screenshot button: ask the desktop for a picture of the screen, unless it is asking.
    pub(super) fn take_screenshot(&mut self) -> Task<Message> {
        let Some(draft) = self.gui.composer_area().draft().cloned() else {
            return Task::none();
        };
        self.attachments
            .take_screenshot()
            .map_or_else(Task::none, |take| {
                tracing::info!("asking the desktop for a screenshot");
                Task::perform(take, move |taken| {
                    Message::Composer(ComposerMsg::ScreenshotTaken {
                        draft,
                        taken,
                    })
                })
            })
    }

    /// Attach the picture to `draft`, whichever room is open by now.
    pub(super) fn screenshot_taken(&mut self, draft: &DraftId, taken: Pasted) -> Task<Message> {
        self.attachments.screenshot_ended();
        match taken {
            Ok(Some(picture)) => {
                tracing::info!(bytes = picture.bytes.len(), "screenshot attached");
                let shown = self.core.attach(draft, picture);
                self.gui.composer_area().show_draft(draft, &shown);
                iced::widget::operation::focus(FIELD_ID)
            }
            Ok(None) => Task::none(),
            Err(why) => {
                tracing::warn!(%why, "no screenshot was taken");
                self.gui.composer_area().fail(why);
                Task::none()
            }
        }
    }

    /// Remove or Escape: drop the shown draft's attachment.
    pub(super) fn remove_attachment(&mut self) -> Task<Message> {
        if let Some(draft) = self.gui.composer_area().draft().cloned() {
            tracing::info!("attachment removed");
            let shown = self.core.discard_attachment(&draft);
            self.gui.composer_area().show_draft(&draft, &shown);
        }
        Task::none()
    }
}
