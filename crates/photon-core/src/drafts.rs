//! Draft text per field, served through `DraftsApi`.
//!
//! A draft survives switching rooms and threads, and a form's draft is cleared when its form
//! closes. The text of a message's draft is also kept between launches
//! ([`crate::kept_drafts`]).
//! A draft's text is the user's message, so nothing here logs it. A draft's attachment waits
//! with it, so a picture pasted in one room stays with that room's draft.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use photon_api::DraftId;
use photon_api::RoomId;
use photon_api::drafts::{DraftAttachment, DraftEdit, DraftError, DraftVm, MentionSpan};
use photon_api::kept_drafts::DraftedRooms;
use photon_api::timeline::{FileToSend, MessageStyle, OutgoingMessage};

/// Every draft the core holds.
#[derive(Default)]
pub struct DraftStore {
    drafts: Mutex<HashMap<DraftId, DraftVm>>,
}

impl fmt::Debug for DraftStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let count = self
            .drafts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len();
        write!(f, "DraftStore({count} drafts)")
    }
}

/// The message to send for draft `id` holding `text` with `mentions`: blank space round it
/// removed, the mentions that lie inside what is left moved to match, and the thread root of a
/// thread's draft. `None` when nothing is left.
pub fn outgoing(id: &DraftId, text: &str, mentions: Vec<MentionSpan>) -> Option<OutgoingMessage> {
    let body = text.trim();
    if body.is_empty() {
        return None;
    }
    let offset = text.len().saturating_sub(text.trim_start().len());
    let end = offset.saturating_add(body.len());
    let mentions = mentions
        .into_iter()
        .filter(|span| span.start >= offset && span.end <= end)
        .map(|span| MentionSpan {
            start: span.start.saturating_sub(offset),
            end: span.end.saturating_sub(offset),
            target: span.target,
        })
        .collect();
    Some(OutgoingMessage {
        body: body.to_owned(),
        thread_root: thread_root(id),
        in_reply_to: None,
        mentions,
        style: MessageStyle::default(),
    })
}

/// The thread a draft sends to: its root for a thread's draft, else `None`.
fn thread_root(id: &DraftId) -> Option<photon_api::EventId> {
    match id {
        DraftId::Thread { root, .. } => Some(root.clone()),
        _ => None,
    }
}

/// The file to send for draft `id`'s `attachment`, to the draft's thread if it has one.
#[must_use]
pub fn outgoing_file(id: &DraftId, attachment: &DraftAttachment) -> FileToSend {
    FileToSend {
        filename: attachment.filename.to_string(),
        // The client takes the file by value; the draft keeps its copy until it is sent.
        bytes: attachment.bytes.to_vec(),
        caption: None,
        thread_root: thread_root(id),
        in_reply_to: None,
    }
}

impl DraftStore {
    /// The drafts of messages with something written in them, in no order.
    pub fn messages(&self) -> Vec<(DraftId, Arc<str>)> {
        self.drafts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter(|(id, draft)| room_of(id).is_some() && !draft.text.trim().is_empty())
            .map(|(id, draft)| (id.clone(), Arc::clone(&draft.text)))
            .collect()
    }

    /// The rooms with a message written, or a file attached, and not sent.
    pub fn rooms(&self) -> DraftedRooms {
        self.drafts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter(|(_, draft)| draft.attachment.is_some() || !draft.text.trim().is_empty())
            .filter_map(|(id, _)| room_of(id).cloned())
            .collect()
    }

    /// Forget the draft of every message, and say which there were.
    pub fn clear_messages(&self) -> Vec<DraftId> {
        self.drafts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extract_if(|id, _| room_of(id).is_some())
            .map(|(id, _)| id)
            .collect()
    }

    /// Put `text` in draft `id`, unless the user has written something there already. Whether
    /// it went in.
    pub fn bring_back(&self, id: &DraftId, text: &str) -> bool {
        let mut drafts = self.drafts.lock().unwrap_or_else(PoisonError::into_inner);
        let draft = drafts.entry(id.clone()).or_default();
        let empty = draft.text.is_empty();
        if empty {
            draft.text = text.into();
        }
        drop(drafts);
        empty
    }

    /// Put `text` in draft `id`, on a line of its own after anything written there.
    pub fn add_line(&self, id: &DraftId, text: &str) {
        let mut drafts = self.drafts.lock().unwrap_or_else(PoisonError::into_inner);
        let draft = drafts.entry(id.clone()).or_default();
        draft.text = if draft.text.trim().is_empty() {
            text.into()
        } else {
            format!("{}\n{text}", draft.text).into()
        };
        drop(drafts);
    }

    pub fn get(&self, id: &DraftId) -> DraftVm {
        self.drafts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(id)
            .cloned()
            .unwrap_or_default()
    }

    pub fn edit(&self, id: &DraftId, edit: DraftEdit) -> Result<DraftVm, DraftError> {
        let mut drafts = self.drafts.lock().unwrap_or_else(PoisonError::into_inner);
        let current = drafts.get(id).cloned().unwrap_or_default();
        let mut next = apply(&current, edit)?;
        next.attachment = current.attachment;
        keep(&mut drafts, id, &next);
        drop(drafts);
        Ok(next)
    }

    /// Put `attachment` on draft `id`, or take it off with `None`.
    pub fn set_attachment(&self, id: &DraftId, attachment: Option<DraftAttachment>) -> DraftVm {
        let mut drafts = self.drafts.lock().unwrap_or_else(PoisonError::into_inner);
        let mut next = drafts.get(id).cloned().unwrap_or_default();
        next.attachment = attachment;
        keep(&mut drafts, id, &next);
        drop(drafts);
        next
    }

    pub fn clear(&self, id: &DraftId) {
        self.drafts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(id);
    }
}

/// The room a draft of a message is in; `None` for any other field.
const fn room_of(id: &DraftId) -> Option<&RoomId> {
    match id {
        DraftId::Composer(room) | DraftId::Thread { room, .. } => Some(room),
        _ => None,
    }
}

/// Hold `draft` as draft `id`, or forget it once nothing is left in it.
fn keep(drafts: &mut HashMap<DraftId, DraftVm>, id: &DraftId, draft: &DraftVm) {
    if draft.text.is_empty() && draft.attachment.is_none() {
        drafts.remove(id);
    } else {
        drafts.insert(id.clone(), draft.clone());
    }
}

const fn check_boundary(text: &str, offset: usize) -> Result<(), DraftError> {
    if offset > text.len() {
        Err(DraftError::OutOfRange { len: text.len() })
    } else if text.is_char_boundary(offset) {
        Ok(())
    } else {
        Err(DraftError::NotCharBoundary)
    }
}

fn check_range(text: &str, start: usize, end: usize) -> Result<(), DraftError> {
    if start >= end || end > text.len() {
        return Err(DraftError::OutOfRange { len: text.len() });
    }
    check_boundary(text, start)?;
    check_boundary(text, end)
}

fn moved(span: &MentionSpan, by: usize, forward: bool) -> MentionSpan {
    let shift = |n: usize| {
        if forward {
            n.saturating_add(by)
        } else {
            n.saturating_sub(by)
        }
    };
    MentionSpan {
        start: shift(span.start),
        end: shift(span.end),
        target: span.target.clone(),
    }
}

fn apply(draft: &DraftVm, edit: DraftEdit) -> Result<DraftVm, DraftError> {
    let text = &*draft.text;
    match edit {
        DraftEdit::Insert { at, text: added } => {
            check_boundary(text, at)?;
            let mut next = String::with_capacity(text.len().saturating_add(added.len()));
            next.push_str(text.get(..at).unwrap_or_default());
            next.push_str(&added);
            next.push_str(text.get(at..).unwrap_or_default());
            let mentions = draft
                .mentions
                .iter()
                .filter_map(|span| {
                    if at <= span.start {
                        Some(moved(span, added.len(), true))
                    } else if at >= span.end {
                        Some(span.clone())
                    } else {
                        None
                    }
                })
                .collect();
            Ok(vm(&next, mentions))
        }
        DraftEdit::DeleteRange { start, end } => {
            check_range(text, start, end)?;
            let mut next = String::from(text);
            next.replace_range(start..end, "");
            let len = end.saturating_sub(start);
            let mentions = draft
                .mentions
                .iter()
                .filter_map(|span| {
                    if span.end <= start {
                        Some(span.clone())
                    } else if span.start >= end {
                        Some(moved(span, len, false))
                    } else {
                        None
                    }
                })
                .collect();
            Ok(vm(&next, mentions))
        }
        DraftEdit::ReplaceAll(next) => Ok(vm(&next, Vec::new())),
        DraftEdit::Mention(span) => {
            check_range(text, span.start, span.end)?;
            if draft
                .mentions
                .iter()
                .any(|other| other.start < span.end && span.start < other.end)
            {
                return Err(DraftError::OverlapsMention);
            }
            let mut mentions = draft.mentions.to_vec();
            mentions.push(span);
            mentions.sort_by_key(|span| span.start);
            Ok(DraftVm {
                text: Arc::clone(&draft.text),
                mentions: mentions.into(),
                attachment: None,
            })
        }
    }
}

fn vm(text: &str, mentions: Vec<MentionSpan>) -> DraftVm {
    DraftVm {
        text: Arc::from(text),
        mentions: mentions.into(),
        attachment: None,
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use photon_api::{RoomId, UserId};

    fn composer(room: &str) -> DraftId {
        DraftId::Composer(RoomId::new(room))
    }

    #[test]
    fn the_message_sent_is_trimmed_and_its_mentions_move_with_it() {
        let span = |start, end| MentionSpan {
            start,
            end,
            target: photon_api::drafts::MentionTarget::User(UserId::new("@bob:example.org")),
        };
        assert_eq!(
            outgoing(
                &composer("!a:example.org"),
                "  hi Bob \n",
                vec![span(5, 8), span(0, 1)]
            ),
            Some(OutgoingMessage {
                body: "hi Bob".to_owned(),
                thread_root: None,
                in_reply_to: None,
                mentions: vec![span(3, 6)],
                style: MessageStyle::Markdown,
            }),
            "trimmed, and a span in the blank space is dropped"
        );
        assert!(
            outgoing(&composer("!a:example.org"), " \n ", Vec::new()).is_none(),
            "blank text sends nothing"
        );
    }

    #[test]
    fn a_thread_draft_goes_to_its_thread() {
        let thread = DraftId::Thread {
            room: RoomId::new("!a:example.org"),
            root: photon_api::EventId::new("$root"),
        };
        let sent = outgoing(&thread, "hi", Vec::new()).expect("a message");
        assert_eq!(sent.thread_root, Some(photon_api::EventId::new("$root")));
        assert_eq!(sent.in_reply_to, None);
    }

    fn mention(start: usize, end: usize, user: &str) -> DraftEdit {
        DraftEdit::Mention(MentionSpan {
            start,
            end,
            target: photon_api::drafts::MentionTarget::User(UserId::new(user)),
        })
    }

    #[test]
    fn the_store_debug_counts_its_drafts_and_never_shows_their_text() {
        let store = DraftStore::default();
        assert_eq!(format!("{store:?}"), "DraftStore(0 drafts)");
        store
            .edit(
                &composer("!room:example.org"),
                DraftEdit::ReplaceAll("hello".to_owned()),
            )
            .expect("a draft is kept");
        let shown = format!("{store:?}");
        assert_eq!(shown, "DraftStore(1 drafts)");
        assert!(!shown.contains("hello"));
    }

    #[test]
    fn a_mention_starting_where_another_ends_is_not_an_overlap() {
        let store = DraftStore::default();
        let id = composer("!room:example.org");
        store
            .edit(&id, DraftEdit::ReplaceAll("hello world".to_owned()))
            .expect("the text is kept");
        store
            .edit(&id, mention(0, 5, "@alice:example.org"))
            .expect("the first mention is kept");
        let vm = store
            .edit(&id, mention(5, 11, "@bob:example.org"))
            .expect("touching the first mention is not an overlap");
        assert_eq!(vm.mentions.len(), 2);
    }
}
