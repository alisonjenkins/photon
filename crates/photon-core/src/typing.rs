//! The typing notices a composer sends, served through `TimelineApi::notice_typing`: a start
//! once the draft holds text, again every [`RESEND`] while it keeps changing, and a stop once it
//! is empty. Both GUIs used to keep their own copy of this.
//!
//! The state holds the draft's text to see whether it changed, so nothing here logs it.

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use photon_api::{DraftId, Millis};

/// How often a "still typing" notice goes out while typing goes on, in milliseconds. The SDK
/// resends no sooner than this, and the server ends a notice 4 s after the last one.
pub const RESEND: u64 = 3_000;

/// What the composer last told the room.
#[derive(Default)]
struct Sent {
    /// The draft these notices are about. Another draft starts afresh: the old room's notice
    /// runs out on its own.
    draft: Option<DraftId>,
    /// The text the draft held at the last look.
    text: Option<Arc<str>>,
    /// Whether the last notice said "typing".
    typing: bool,
    /// When the last "typing" notice went.
    at: Option<Millis>,
}

/// The last typing notice the composer sent.
#[derive(Default)]
pub struct TypingNotice(Mutex<Sent>);

impl fmt::Debug for TypingNotice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sent = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        f.debug_struct("TypingNotice")
            .field("draft", &sent.draft)
            .field("typing", &sent.typing)
            .field("at", &sent.at)
            .finish_non_exhaustive()
    }
}

impl TypingNotice {
    /// The notice due now that draft `id` holds `text`: `Some(true)` to start or keep a notice
    /// going, `Some(false)` to end it, `None` when nothing is due. `now` is a monotonic clock.
    pub fn due(&self, id: &DraftId, text: &Arc<str>, now: Millis) -> Option<bool> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .due(id, text, now)
    }
}

impl Sent {
    fn due(&mut self, id: &DraftId, text: &Arc<str>, now: Millis) -> Option<bool> {
        if self.draft.as_ref() != Some(id) {
            *self = Self {
                draft: Some(id.clone()),
                ..Self::default()
            };
        }
        if self.text.as_deref() == Some(&**text) {
            return None;
        }
        self.text = Some(Arc::clone(text));
        let typing = !text.trim().is_empty();
        if typing {
            let fresh = self
                .at
                .is_some_and(|at| now.0.saturating_sub(at.0) < RESEND);
            if self.typing && fresh {
                return None;
            }
            self.at = Some(now);
        } else if !self.typing {
            return None;
        }
        self.typing = typing;
        Some(typing)
    }
}

#[cfg(test)]
mod tests {
    use photon_api::RoomId;

    use super::*;

    fn general() -> DraftId {
        DraftId::Composer(RoomId::new("!general:example.org"))
    }

    #[test]
    fn a_notice_starts_is_kept_alive_and_ends() {
        let notice = TypingNotice::default();
        let id = general();
        assert_eq!(
            notice.due(&id, &Arc::from(""), Millis(0)),
            None,
            "an empty draft says nothing"
        );
        assert_eq!(notice.due(&id, &Arc::from("h"), Millis(0)), Some(true));
        assert_eq!(notice.due(&id, &Arc::from("hi"), Millis(1_000)), None);
        assert_eq!(
            notice.due(&id, &Arc::from("hi!"), Millis(RESEND - 1)),
            None,
            "too soon to say it again"
        );
        assert_eq!(notice.due(&id, &Arc::from("hi!!"), Millis(RESEND)), Some(true));
        assert_eq!(notice.due(&id, &Arc::from(" "), Millis(RESEND)), Some(false));
        assert_eq!(notice.due(&id, &Arc::from(""), Millis(RESEND)), None);
    }

    #[test]
    fn unchanged_text_sends_nothing_however_late() {
        let notice = TypingNotice::default();
        let id = general();
        assert_eq!(notice.due(&id, &Arc::from("hi"), Millis(0)), Some(true));
        assert_eq!(
            notice.due(&id, &Arc::from("hi"), Millis(RESEND * 10)),
            None,
            "a caret move is not typing"
        );
    }

    #[test]
    fn another_draft_starts_afresh() {
        let notice = TypingNotice::default();
        let thread = DraftId::Thread {
            room: RoomId::new("!general:example.org"),
            root: photon_api::EventId::new("$root"),
        };
        assert_eq!(notice.due(&general(), &Arc::from("hi"), Millis(0)), Some(true));
        assert_eq!(
            notice.due(&thread, &Arc::from("hi"), Millis(1)),
            Some(true),
            "the thread's room was never told"
        );
        assert_eq!(
            notice.due(&thread, &Arc::from(""), Millis(2)),
            Some(false),
            "the stop goes where the start went"
        );
    }

    #[test]
    fn the_debug_form_leaves_out_what_is_written() {
        let notice = TypingNotice::default();
        let _ = notice.due(&general(), &Arc::from("secret plans"), Millis(0));
        let shown = format!("{notice:?}");
        assert!(!shown.contains("secret"), "{shown}");
        assert!(shown.contains("typing: true"), "{shown}");
    }
}
