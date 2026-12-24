//! Quoting in a reply the words selected in the message it answers.

use iced::Task;
use iced::advanced::widget::operation;
use photon_api::EventId;
use photon_api::PhotonCore;
use photon_api::quote::quote_of;

use super::Message;
use super::Shell;
use crate::composer::ComposerMsg;

/// Read what is selected, now that a reply to `event` began.
pub(super) fn selected(event: EventId) -> Task<Message> {
    iced::advanced::widget::operate(operation::text::copy()).map(move |selected| {
        Message::Composer(ComposerMsg::Quote {
            event: event.clone(),
            selected,
        })
    })
}

impl<C: PhotonCore> Shell<C> {
    /// Quote `selected` under what is written, if it is a part of `event`, and select nothing any
    /// more, so that it is not quoted again.
    pub(super) fn quote(&mut self, event: &EventId, selected: &str) -> Task<Message> {
        let composer = self.gui.composer_area();
        if composer.reply().is_none() {
            return Task::none();
        }
        let written = composer.text();
        let (timeline, thread) = (self.core.timeline().snapshot(), self.core.thread().snapshot());
        let quoted = timeline
            .rows
            .iter()
            .chain(thread.rows.iter())
            .find(|row| row.event_id.as_ref() == Some(event))
            .and_then(|row| quote_of(selected, &row.body, &written));
        let Some(quoted) = quoted else {
            return Task::none();
        };
        tracing::info!("quoting a part of a message");
        let end = written.len();
        let edits = self.gui.composer_area().replace(end, end, &quoted);
        self.apply_draft_edits(edits);
        iced::widget::operation::text::deselect()
    }
}
