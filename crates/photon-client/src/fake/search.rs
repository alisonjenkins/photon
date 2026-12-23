//! Searching the fake's messages, with the same words and filters as the real index.

use super::{EventItem, FakeClient, FakeError, ItemBody, ItemContent, Operation, remote_id};
use crate::{Holds, MentionTarget, RoomKind, SearchHit, SearchPage, SearchQuery, SearchScope};

/// How many messages one page of a search holds; small, so a test can page.
const PAGE: usize = 3;

impl FakeClient {
    /// The messages matching `query`, newest first, after the first `skip`.
    ///
    /// # Errors
    /// The scripted failure, or [`FakeError::SignedOut`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn search_messages(
        &self,
        query: &SearchQuery,
        skip: usize,
    ) -> Result<SearchPage, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::SearchMessages)?;
        Self::signed_in(&state, Operation::SearchMessages)?;
        let mut hits: Vec<SearchHit> = state
            .rooms
            .iter()
            .filter(|room| match &query.scope {
                SearchScope::Everywhere => true,
                SearchScope::DirectMessages => room.kind == RoomKind::Direct,
                SearchScope::Rooms(rooms) => rooms.contains(&room.room_id),
            })
            .flat_map(|room| {
                let hidden = state.history.get(&room.room_id).into_iter().flatten();
                let shown = state.timelines.get(&room.room_id).into_iter().flatten();
                hidden.chain(shown).map(|item| (&room.room_id, item))
            })
            .filter_map(|(room, item)| match &item.body {
                ItemBody::Event(event) => hit(room, event, query),
                _ => None,
            })
            .collect();
        // Stable, so messages sent at the same time stay newest first once turned around.
        hits.sort_by_key(|hit| hit.sent_ms);
        hits.reverse();
        let next = skip.saturating_add(PAGE);
        let more = hits.len() > next;
        Ok(SearchPage {
            hits: hits.into_iter().skip(skip).take(PAGE).collect(),
            next: more.then_some(next),
        })
    }
}

fn hit(room_id: &str, event: &EventItem, query: &SearchQuery) -> Option<SearchHit> {
    let (ItemContent::Text { body: text, .. } | ItemContent::Notice { body: text, .. }) =
        &event.content
    else {
        return None;
    };
    let holds = |held: &Holds| *held == Holds::Link && text.contains("://");
    let matches = query.words.iter().all(|words| says(text, words))
        && (query.senders.is_empty() || query.senders.contains(&event.sender.user_id))
        && (query.mentions.is_empty() || mentions_any(event, &query.mentions))
        && query.has.iter().all(holds)
        && (!query.in_thread || event.thread_root.is_some())
        && query.from_ms.is_none_or(|from| event.timestamp_ms >= from)
        && query.until_ms.is_none_or(|until| event.timestamp_ms < until);
    matches.then(|| {
        Some(SearchHit {
            room_id: room_id.to_owned(),
            event_id: remote_id(event)?.to_owned(),
            thread_root: event.thread_root.clone(),
            sender: event.sender.clone(),
            sent_ms: event.timestamp_ms,
            text: text.clone(),
        })
    })?
}

fn mentions_any(event: &EventItem, users: &[String]) -> bool {
    event.mentions.iter().any(|mention| match &mention.target {
        MentionTarget::User(user) => users.contains(user),
        MentionTarget::RoomLink(_) => false,
        MentionTarget::Room => true,
    })
}

fn says(text: &str, words: &crate::SearchWords) -> bool {
    let text = text.to_lowercase();
    let wanted = words.text.to_lowercase();
    text.match_indices(&wanted).any(|(at, _)| {
        let edge = |letter: Option<char>| letter.is_none_or(|letter| !letter.is_alphanumeric());
        let before = text.get(..at).and_then(|text| text.chars().next_back());
        let after = text
            .get(at.saturating_add(wanted.len())..)
            .and_then(|text| text.chars().next());
        edge(before) && (words.unfinished || edge(after))
    })
}
