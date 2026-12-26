//! A search without an index: it reads every message this device keeps of the rooms asked for.
//!
//! For the browser, which has no index. It keeps what it has shown or received, so a search is
//! over that. The rooms are read one at a time, so that the page can draw between them.

use std::cmp::Reverse;
use std::collections::HashMap;

use matrix_sdk::Room;
use matrix_sdk::deserialized_responses::TimelineEvent;
use matrix_sdk::ruma::OwnedEventId;
use matrix_sdk::ruma::events::room::message::{
    OriginalSyncRoomMessageEvent, Relation, RoomMessageEventContentWithoutRelation,
};

use super::check::PAGE_HITS;
use super::check::PAGE_READS;
use super::check::SearchMessagesError;
use super::check::matches;
use super::check::message_of;
use super::check::name_in;
use super::check::thread_root;
use super::reactions::events;
use super::reactions::rooms;
use super::reactions::unread;
use super::replies::answers;
use super::{SearchHit, SearchPage, SearchQuery, SearchWords};
use crate::SignedIn;
use crate::origin::is_encrypted;
use crate::origin::sent_as;
use crate::valid_edit::is_valid_edit;

/// A message, what it says now, and the event that says it.
struct Said {
    room: Room,
    message: OriginalSyncRoomMessageEvent,
    says: RoomMessageEventContentWithoutRelation,
    event: TimelineEvent,
}

/// Like `search_messages`, among the messages kept on this device and without an index.
///
/// # Errors
/// [`SearchMessagesError`] when what is kept cannot be read.
#[tracing::instrument(name = "search.kept", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn search_kept(
    signed_in: &SignedIn,
    query: &SearchQuery,
    skip: usize,
) -> Result<SearchPage, SearchMessagesError> {
    let client = &signed_in.client;
    if !query.reacted_to.is_empty() {
        return super::reactions::search(client, query, skip).await;
    }
    let mut found = Vec::new();
    for room in rooms(client, &query.scope).await? {
        let kept = events(client)
            .await?
            .get_room_events(room.room_id(), Some("m.room.message"), None)
            .await
            .map_err(unread)?;
        found.extend(asked_for(&room, kept, query));
    }
    found.sort_by_key(|said| Reverse(said.message.origin_server_ts));
    let mut read = 0_usize;
    let mut hits = Vec::new();
    for said in found.iter().skip(skip).take(PAGE_READS) {
        if hits.len() == PAGE_HITS {
            break;
        }
        read = read.saturating_add(1);
        let by = &said.message.sender;
        if answers(client, query, said.room.room_id(), &said.message).await
            && !client.is_user_ignored(by).await
        {
            hits.push(hit(said).await);
        }
    }
    let next = skip.saturating_add(read);
    let more = next < found.len();
    tracing::debug!(hits = hits.len(), read, more, "kept messages searched");
    Ok(SearchPage {
        hits,
        next: more.then_some(next),
    })
}

/// The messages among `kept` that `query` asks for, as they read after their newest edit.
fn asked_for(room: &Room, kept: Vec<TimelineEvent>, query: &SearchQuery) -> Vec<Said> {
    let mut messages = HashMap::new();
    let mut edits: HashMap<OwnedEventId, Vec<_>> = HashMap::new();
    for event in kept {
        let Some(message) = message_of(&event) else {
            continue;
        };
        if let Some(Relation::Replacement(edit)) = &message.content.relates_to {
            let edited = edits.entry(edit.event_id.clone()).or_default();
            edited.push((message.origin_server_ts, edit.new_content.clone(), event));
        } else {
            messages.insert(message.event_id.clone(), (message, event));
        }
    }
    let read = messages.into_iter().map(|(id, (message, event))| {
        let newest = edits
            .remove(&id)
            .unwrap_or_default()
            .into_iter()
            .filter(|(_, _, edit)| is_valid_edit(&event, edit))
            .max_by_key(|&(at, ..)| at);
        let (says, event) = match newest {
            Some((_, says, edit)) => (says, edit),
            None => (message.content.clone().into(), event),
        };
        Said {
            room: room.clone(),
            message,
            says,
            event,
        }
    });
    read.filter(|said| is_asked_for(said, query)).collect()
}

fn is_asked_for(said: &Said, query: &SearchQuery) -> bool {
    let sent_ms = u64::from(said.message.origin_server_ts.get());
    let sender = said.message.sender.as_str();
    query.from_ms.is_none_or(|from| sent_ms >= from)
        && query.until_ms.is_none_or(|until| sent_ms < until)
        && (query.senders.is_empty() || query.senders.iter().any(|id| id == sender))
        && matches(query, &said.message, &said.says)
        && says_all(said.says.msgtype.body(), &query.words)
}

/// Whether `text` says every one of `asked`. Like the index it goes by words, in any case, and
/// passes over what stands between them.
fn says_all(text: &str, asked: &[SearchWords]) -> bool {
    if asked.is_empty() {
        return true;
    }
    let text = spaced(text);
    asked.iter().all(|words| {
        let mut wanted = spaced(&words.text);
        if words.unfinished {
            wanted.pop();
        }
        text.contains(&wanted)
    })
}

/// The words of `text` in lower case, with a space before and after each.
fn spaced(text: &str) -> String {
    let mut spaced = String::from(" ");
    let words = text.split(|letter: char| !letter.is_alphanumeric());
    for word in words.filter(|word| !word.is_empty()) {
        spaced.push_str(&word.to_lowercase());
        spaced.push(' ');
    }
    spaced
}

async fn hit(said: &Said) -> SearchHit {
    let Said {
        room,
        message,
        says,
        event,
    } = said;
    SearchHit {
        room_id: room.room_id().to_string(),
        event_id: message.event_id.to_string(),
        thread_root: thread_root(message).map(ToString::to_string),
        sender: name_in(room, &message.sender).await,
        sent_ms: message.origin_server_ts.get().into(),
        text: says.msgtype.body().to_owned(),
        decryption: sent_as(event, is_encrypted(room).await),
        reaction: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn says(text: &str, wanted: &str, unfinished: bool) -> bool {
        says_all(
            text,
            &[SearchWords {
                text: wanted.to_owned(),
                unfinished,
            }],
        )
    }

    #[test]
    fn whole_words_are_found_in_any_case_past_punctuation() {
        assert!(says("A big, LUNCH!", "big lunch", false));
        assert!(!says("the lunches", "lunch", false));
        assert!(!says("lunch, big", "big lunch", false));
    }

    #[test]
    fn the_last_word_may_go_on() {
        assert!(says("the lunches", "lun", true));
        assert!(says("a big lunch", "big lun", true));
        assert!(!says("a prelunch", "lun", true));
    }

    #[test]
    fn punctuation_alone_asks_for_nothing() {
        assert!(says("anything", "?!", false));
        assert!(says("", "?!", true));
    }
}
