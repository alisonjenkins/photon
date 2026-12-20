//! Attaching to the open draft: a file from the desktop's chooser, sent at once, and a
//! pasted picture, kept on the draft until it is sent or removed.

use iced::Task;
use photon_api::PhotonCore;
use photon_api::frontend::ComposerView;
use photon_api::timeline::FileToSend;

use super::Held;
use super::Message;
use super::Shell;
use crate::attach::Chosen;
use crate::attach::Pasted;
use crate::composer::ComposerMsg;

impl<C: PhotonCore> Shell<C> {
    /// Open the file chooser for the open room, unless it is open already.
    pub(super) fn choose_file(&mut self) -> Task<Message> {
        if !matches!(self.session, Held::SignedIn(_))
            || self.gui.composer_area().draft().is_none()
        {
            return Task::none();
        }
        self.attachments.choose().map_or_else(Task::none, |choose| {
            tracing::info!("opening the file chooser");
            Task::perform(choose, |chosen| Message::Composer(ComposerMsg::Chosen(chosen)))
        })
    }

    /// Send the chosen file to the open room or thread at once, as Bevy does.
    pub(super) fn chosen(&mut self, chosen: Chosen) -> Task<Message> {
        self.attachments.choose_ended();
        let file = match chosen {
            Ok(Some(file)) => file,
            Ok(None) => {
                tracing::debug!("file chooser closed without a file");
                return Task::none();
            }
            Err(why) => {
                tracing::warn!(%why, "no file attached");
                self.gui.composer_area().fail(why);
                return Task::none();
            }
        };
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        let thread_root = self.gui.timeline_area().thread_root().cloned();
        tracing::info!(bytes = file.bytes.len(), "sending a chosen file");
        self.gui.composer_area().sending();
        let send = self.core.send_file(
            session,
            FileToSend {
                filename: file.filename,
                bytes: file.bytes,
                thread_root,
            },
        );
        Task::perform(send, |result| {
            Message::Composer(ComposerMsg::FileSent(
                result.map_err(|failed| failed.to_string()),
            ))
        })
    }

    /// A chosen file's send ended.
    pub(super) fn file_sent(&mut self, result: Result<(), String>) -> Task<Message> {
        match &result {
            Ok(()) => tracing::info!("file sent"),
            Err(error) => tracing::warn!(%error, "file not sent"),
        }
        self.gui.composer_area().sent(result);
        Task::none()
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
            // Text, files or nothing: the field already pasted any text.
            Ok(None) => return Task::none(),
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
