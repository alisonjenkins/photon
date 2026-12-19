//! Draft text per field, served through `DraftsApi`.
//!
//! Drafts live in memory for the run of the app, as the Bevy composer kept them: a draft
//! survives switching rooms and threads, and a form's draft is cleared when its form closes.
//! A draft's text is the user's message, so nothing here logs it.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use photon_api::DraftId;
use photon_api::drafts::{DraftEdit, DraftError, DraftVm, MentionSpan};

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

impl DraftStore {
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
        let next = apply(&current, edit)?;
        if next.text.is_empty() {
            drafts.remove(id);
        } else {
            drafts.insert(id.clone(), next.clone());
        }
        drop(drafts);
        Ok(next)
    }

    pub fn clear(&self, id: &DraftId) {
        self.drafts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(id);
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
            })
        }
    }
}

fn vm(text: &str, mentions: Vec<MentionSpan>) -> DraftVm {
    DraftVm {
        text: Arc::from(text),
        mentions: mentions.into(),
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
