//! Editing the attached picture: what the card asks of the core, and what it puts on the draft.

use std::sync::Arc;

use iced::Task;
use photon_api::PhotonCore;
use photon_api::drafts::DraftAttachment;
use photon_api::frontend::ComposerView;
use photon_api::picture_edit::NotEditable;
use photon_api::picture_edit::PictureEdit;

use super::Message;
use super::Shell;
use crate::composer::ComposerMsg;
use crate::picture_edit::Ask;
use crate::picture_edit::PictureEditMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn edit_picture(&mut self, message: PictureEditMsg) -> Task<Message> {
        let area = &mut self.gui.picture_edit;
        let ask = match message {
            PictureEditMsg::Open => {
                let composer = self.gui.composer_area();
                let draft = composer.draft().cloned();
                let attached = composer.attachment().cloned();
                let Some((draft, attached)) = draft.zip(attached) else {
                    return Task::none();
                };
                tracing::info!(bytes = attached.bytes.len(), "editing the attached picture");
                self.gui.picture_edit.open(draft, &attached)
            }
            PictureEditMsg::Move(spot) => {
                area.point_at(spot);
                None
            }
            PictureEditMsg::Press => {
                area.press();
                None
            }
            PictureEditMsg::Release => area.release(),
            PictureEditMsg::Tool(tool) => {
                area.use_tool(tool);
                None
            }
            PictureEditMsg::Ink(ink) => {
                area.use_ink(ink);
                None
            }
            PictureEditMsg::Turn => area.add(PictureEdit::Turn),
            PictureEditMsg::Undo => area.undo(),
            PictureEditMsg::Drawn { made, result } => {
                let next = area.drawn(made, result);
                if next.is_none() {
                    return self.keep_picture();
                }
                next
            }
            PictureEditMsg::Done if area.is_changed() => {
                area.end();
                return self.keep_picture();
            }
            // Done here means as it was, so the file is not written again.
            PictureEditMsg::Cancel | PictureEditMsg::Done => {
                area.close();
                None
            }
            PictureEditMsg::Kept(kept) => {
                self.picture_kept(kept);
                None
            }
        };
        ask.map_or_else(Task::none, |ask| self.make_picture(ask))
    }

    fn make_picture(&self, ask: Ask) -> Task<Message> {
        let Ask { made, file, edits } = ask;
        Task::perform(self.core.edited_picture(file, edits), move |result| {
            to_card(PictureEditMsg::Drawn { made, result })
        })
    }

    /// Once Done was pressed and the last edit is in the picture, make it a file.
    fn keep_picture(&mut self) -> Task<Message> {
        self.gui
            .picture_edit
            .ended()
            .map_or_else(Task::none, |(filename, picture)| {
                Task::perform(self.core.edited_attachment(filename, picture), |kept| {
                    to_card(PictureEditMsg::Kept(kept))
                })
            })
    }

    /// Put the edited picture on its message, if the one it was made from still waits there.
    fn picture_kept(&mut self, kept: Result<DraftAttachment, NotEditable>) {
        let Some((draft, file)) = self.gui.picture_edit.editing() else {
            return;
        };
        let (draft, file) = (draft.clone(), Arc::clone(file));
        match kept {
            Ok(attachment) => {
                let waiting = self.core.draft(&draft).attachment;
                if waiting.is_some_and(|waiting| Arc::ptr_eq(&waiting.bytes, &file)) {
                    tracing::info!(bytes = attachment.bytes.len(), "picture edited");
                    let shown = self.core.attach(&draft, attachment);
                    self.gui.composer_area().show_draft(&draft, &shown);
                }
                self.gui.picture_edit.close();
            }
            Err(error) => self.gui.picture_edit.fail(error),
        }
    }
}

const fn to_card(message: PictureEditMsg) -> Message {
    Message::Composer(ComposerMsg::EditPicture(message))
}
