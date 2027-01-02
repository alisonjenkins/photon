//! Attaching to the open draft: files from the desktop's chooser, and a pasted picture, kept on
//! the draft until it is sent or removed.

use iced::Task;
use iced::widget::text_editor::{Action, Edit};
use photon_api::DraftId;
use photon_api::PhotonCore;
use photon_api::drafts::DraftAttachment;
use photon_api::frontend::ComposerView;

use super::Held;
use super::Message;
use super::Shell;
use crate::attach::Pasted;
use crate::composer::ComposerMsg;
use crate::composer;
use crate::composer::ComposerArea;
use crate::send_files::At;
use crate::send_files::SendFilesMsg;
use crate::thread_window::OwnWindow;

impl<C: PhotonCore> Shell<C> {
    /// The field of window `at`.
    pub(super) const fn composer_at(&mut self, at: At) -> &mut ComposerArea {
        match at {
            At::Main => &mut self.gui.composer,
            At::Window(which) => &mut self.gui.own_window(which).composer,
        }
    }

    /// Show what `draft` now holds in every window whose field has it.
    pub(super) fn show_everywhere(&mut self, draft: &DraftId) {
        let shown = self.core.draft(draft);
        for at in [
            At::Main,
            At::Window(OwnWindow::Room),
            At::Window(OwnWindow::Thread),
        ] {
            self.composer_at(at).follow(draft, || shown.clone());
        }
    }

    /// Open the file chooser for what window `at` shows, unless it is open already.
    pub(super) fn choose_file(&mut self, at: At) -> Task<Message> {
        if !matches!(self.session, Held::SignedIn(_))
            || self.composer_at(at).draft().is_none()
        {
            return Task::none();
        }
        self.attachments
            .choose_many()
            .map_or_else(Task::none, |choose| {
                tracing::info!("opening the file chooser");
                Task::perform(choose, move |chosen| {
                    at.files(SendFilesMsg::Chosen(chosen))
                })
            })
    }

    /// Ctrl+V: read the clipboard for a picture, unless a read is running.
    pub(super) fn paste(&mut self, at: At) -> Task<Message> {
        self.attachments.read().map_or_else(Task::none, |read| {
            Task::perform(read, move |pasted| {
                at.composer(ComposerMsg::Pasted(pasted))
            })
        })
    }

    /// Make a pasted picture the attachment of the draft window `at` shows.
    pub(super) fn pasted(&mut self, at: At, pasted: Pasted) -> Task<Message> {
        self.attachments.read_ended();
        let attachment = match pasted {
            Ok(Some(attachment)) => attachment,
            // The field already pasted any text; files wait on a card.
            Ok(None) => {
                return Task::perform(self.attachments.copied(), move |found| {
                    at.files(SendFilesMsg::Found(found))
                });
            }
            Err(why) => {
                tracing::warn!(%why, "the pasted picture was not attached");
                self.composer_at(at).fail(why);
                return Task::none();
            }
        };
        let Some(draft) = self.composer_at(at).draft().cloned() else {
            return Task::none();
        };
        tracing::info!(bytes = attachment.bytes.len(), "picture pasted");
        // Paste in a phone's menu also looked for text, and may have said there was none.
        self.composer_at(at).clear_notice();
        self.core.attach(&draft, attachment);
        self.show_everywhere(&draft);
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
                iced::widget::operation::focus(composer::FIELD_ID)
            }
            Ok(None) => Task::none(),
            Err(why) => {
                tracing::warn!(%why, "no screenshot was taken");
                self.gui.composer_area().fail(why);
                Task::none()
            }
        }
    }

    /// Make a paste too long for a message the attachment of `draft`, as a text file, and say
    /// whether it was. An edit takes no file, and a file that already waits is not replaced.
    pub(super) fn long_paste(&mut self, at: At, draft: &DraftId, action: &Action) -> bool {
        let Action::Edit(Edit::Paste(text)) = action else {
            return false;
        };
        let composer = self.composer_at(at);
        if composer.editing().is_some() || composer.attachment().is_some() {
            return false;
        }
        let Some(attachment) = DraftAttachment::of_long_paste(text) else {
            return false;
        };
        tracing::info!(bytes = attachment.bytes.len(), "long paste attached as a file");
        self.core.attach(draft, attachment);
        self.show_everywhere(draft);
        true
    }

    /// Put the long paste that waits as a file in the field instead.
    pub(super) fn paste_as_text(&mut self, at: At) -> Task<Message> {
        let composer = self.composer_at(at);
        let Some(text) = composer
            .attachment()
            .and_then(DraftAttachment::pasted_text)
            .map(ToOwned::to_owned)
        else {
            return Task::none();
        };
        self.remove_attachment(at);
        let edits = self.composer_at(at).insert_at_caret(&text);
        let (field, written) = match at {
            At::Main => {
                self.apply_draft_edits(edits);
                (composer::FIELD_ID, self.typing())
            }
            At::Window(which) => {
                self.edit_window_draft(which, edits);
                (which.field_id(), self.after_writing(which))
            }
        };
        Task::batch([iced::widget::operation::focus(field), written])
    }

    /// Remove or Escape: drop the attachment of the draft window `at` shows.
    pub(super) fn remove_attachment(&mut self, at: At) {
        if let Some(draft) = self.composer_at(at).draft().cloned() {
            tracing::info!("attachment removed");
            self.core.discard_attachment(&draft);
            self.show_everywhere(&draft);
        }
    }
}
