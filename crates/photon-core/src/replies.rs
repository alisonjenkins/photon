//! The message each room's draft answers, and the words its reply pill says: whom the reply
//! answers, and the start of their message. Served through `DraftsApi`.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use photon_api::drafts::ReplyVm;
use photon_api::timeline::TimelineVm;
use photon_api::{DraftId, EventId};
use photon_text::tr;

use crate::present::preview;

/// How much of the answered message the pill shows, in characters.
const LABEL_CHARS: usize = 60;

/// What the pill says for a reply to a message from `sender` whose text is `body`.
#[must_use]
pub fn reply_label(sender: &str, body: &str) -> String {
    tr!(
        "Replying to {sender}: {text}",
        sender = sender,
        text = preview(body, LABEL_CHARS)
    )
}

/// The reply draft `id` makes to `event`, when `id` is the composer of the room `shown` holds
/// and `shown` holds `event`.
#[must_use]
pub fn reply_in(shown: &TimelineVm, id: &DraftId, event: &EventId) -> Option<ReplyVm> {
    let DraftId::Composer(room) = id else {
        return None;
    };
    if shown.room.as_ref() != Some(room) {
        return None;
    }
    let row = shown
        .rows
        .iter()
        .find(|row| row.event_id.as_ref() == Some(event))?;
    Some(ReplyVm {
        event: event.clone(),
        label: reply_label(&row.sender, &row.body).into(),
    })
}

/// The reply of each draft that answers a message.
#[derive(Debug, Default)]
pub struct ReplyStore {
    replies: Mutex<HashMap<DraftId, ReplyVm>>,
}

impl ReplyStore {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<DraftId, ReplyVm>> {
        self.replies.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Draft `id` now answers `reply`.
    pub fn set(&self, id: &DraftId, reply: ReplyVm) {
        self.lock().insert(id.clone(), reply);
    }

    #[must_use]
    pub fn get(&self, id: &DraftId) -> Option<ReplyVm> {
        self.lock().get(id).cloned()
    }

    pub fn cancel(&self, id: &DraftId) {
        self.lock().remove(id);
    }

    /// No draft answers anything now.
    pub fn clear(&self) {
        self.lock().clear();
    }

    /// Draft `id` was sent answering `answered`; it is done unless another took its place.
    pub fn sent(&self, id: &DraftId, answered: &EventId) {
        let mut replies = self.lock();
        if replies.get(id).is_some_and(|reply| reply.event == *answered) {
            replies.remove(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_reply_names_the_sender_and_the_whole_message() {
        assert_eq!(reply_label("Alice", "lunch?"), "Replying to Alice: lunch?");
    }

    #[test]
    fn a_long_message_is_cut_with_an_ellipsis() {
        let body = "a".repeat(LABEL_CHARS + 10);
        let cut = format!("{}...", "a".repeat(LABEL_CHARS));
        assert_eq!(
            reply_label("Alice", &body),
            format!("Replying to Alice: {cut}")
        );
    }

    #[test]
    fn only_the_first_line_of_a_multi_line_message_is_shown() {
        assert_eq!(
            reply_label("Alice", "lunch?\nbring the bread"),
            "Replying to Alice: lunch?..."
        );
    }
}
