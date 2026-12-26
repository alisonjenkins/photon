//! Editing a sent message in the field of the main window, or of a window of its own.

use std::sync::Arc;

use iced::Task;
use iced::widget::operation;
use photon_api::DraftId;
use photon_api::EventId;
use photon_api::PhotonCore;
use photon_api::drafts::DraftEdit;
use photon_api::frontend::ComposerView as _;
use photon_api::capabilities::CanEdit;
use photon_api::timeline::EditFailed;
use photon_api::timeline::TimelineRow;

use super::Held;
use super::Message;
use super::Shell;
use crate::composer;
use crate::composer::ComposerMsg;
use crate::composer::Editing;
use crate::send_files::At;

impl<C: PhotonCore> Shell<C> {
    /// Put `event`'s text, `body`, in the field of window `at`, whose next send replaces it.
    pub(super) fn start_edit(
        &mut self,
        at: At,
        event: EventId,
        body: &str,
        cap: CanEdit,
    ) -> Task<Message> {
        tracing::info!("editing a message");
        let editing = Editing {
            event,
            body: body.into(),
            cap,
            preview: composer::preview(body),
        };
        // An edit replaces the reply, in the core too.
        if let Some(draft) = self.composer_at(at).draft().cloned() {
            self.core.cancel_reply(&draft);
        }
        let edits = self.composer_at(at).start_edit(editing, body);
        let written = self.written_at(at, edits);
        let field = match at {
            At::Main => composer::FIELD_ID,
            At::Window(which) => which.field_id(),
        };
        Task::batch([operation::focus(field), written])
    }

    /// Edit the newest message of this account that is on show in window `at`.
    pub(super) fn edit_last(&mut self, at: At) -> Task<Message> {
        let timeline = match at {
            At::Main => &self.gui.timeline,
            At::Window(which) => &self.gui.own_window(which).timeline,
        };
        timeline
            .last_editable()
            .map_or_else(Task::none, |(event, body, cap)| {
                self.start_edit(at, event, &body, cap)
            })
    }

    /// Drop the edit in window `at` and empty its field.
    pub(super) fn cancel_edit(&mut self, at: At) -> Task<Message> {
        let edits = self.composer_at(at).cancel_edit();
        self.written_at(at, edits)
    }

    /// Send the edit in window `at`, if its draft holds anything.
    pub(super) fn send_edit(&mut self, at: At, editing: Editing) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        let composer = match at {
            At::Main => &mut self.gui.composer,
            At::Window(which) => &mut self.gui.own_window(which).composer,
        };
        let Some(draft) = composer.draft().cloned() else {
            return Task::none();
        };
        let text = self.core.draft(&draft).text;
        let body = text.trim();
        if body.is_empty() {
            return Task::none();
        }
        composer.sending();
        let edit = self
            .core
            .edit(session, &editing.event, body.to_owned(), &editing.cap);
        let event = editing.event;
        Task::perform(edit, move |result| {
            at.composer(ComposerMsg::Edited {
                draft: draft.clone(),
                text: Arc::clone(&text),
                event: event.clone(),
                result,
            })
        })
    }

    /// The edit of `event` with `text`, sent from `draft` in window `at`, went as `result` says.
    pub(super) fn edited(
        &mut self,
        at: At,
        draft: &DraftId,
        text: &str,
        event: &EventId,
        result: Result<(), EditFailed>,
    ) -> Task<Message> {
        match &result {
            Ok(()) => {
                tracing::info!("message edited");
                if *self.core.draft(draft).text == *text {
                    self.core.clear_draft(draft);
                }
                self.composer_at(at).edit_sent(draft, event);
            }
            Err(error) => tracing::warn!(%error, "message not edited"),
        }
        self.composer_at(at).sent(result);
        let left = self.core.draft(draft);
        self.composer_at(at).show_draft(draft, &left);
        self.show_everywhere(draft);
        self.follow_writing(at)
    }

    /// End the edit under way in window `at` when `rows` say its message can no longer be
    /// edited: it was deleted, here or on another device. A message `rows` do not hold may
    /// still be there.
    pub(super) fn end_edit_of_deleted(&mut self, at: At, rows: &[TimelineRow]) {
        let deleted = self.composer_at(at).editing().is_some_and(|editing| {
            rows.iter()
                .any(|row| row.event_id.as_ref() == Some(&editing.event) && row.edit.is_none())
        });
        if deleted {
            tracing::info!("the message being edited was deleted; ending the edit");
            let edits = self.composer_at(at).edited_deleted();
            self.apply_edits(at, edits);
        }
    }

    /// Hand `edits` of the draft in window `at` to the core.
    fn apply_edits(&mut self, at: At, edits: Vec<DraftEdit>) {
        match at {
            At::Main => self.apply_draft_edits(edits),
            At::Window(which) => self.edit_window_draft(which, edits),
        }
    }

    /// Hand `edits` to the core, and do what follows on writing in window `at`.
    fn written_at(&mut self, at: At, edits: Vec<DraftEdit>) -> Task<Message> {
        self.apply_edits(at, edits);
        self.follow_writing(at)
    }

    /// The text in window `at` changed: its lists follow, and the room hears of the typing.
    pub(super) fn follow_writing(&mut self, at: At) -> Task<Message> {
        match at {
            At::Main => {
                let suggested = self.suggest_emoji();
                Task::batch([suggested, self.typing()])
            }
            At::Window(which) => self.after_writing(which),
        }
    }
}
