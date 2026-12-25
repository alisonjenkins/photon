//! Fetch the message each reply on screen answers, when the timeline does not hold it.
//!
//! The SDK finds the answered message among those it has loaded, and only there. For one from
//! further back, or one outside the open thread, it waits to be asked. What it then finds
//! arrives as a change of the reply.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use matrix_sdk::Room;
use matrix_sdk::deserialized_responses::TimelineEvent;
use matrix_sdk::ruma::events::{AnySyncMessageLikeEvent, AnySyncTimelineEvent};
use matrix_sdk::ruma::{EventId, OwnedEventId, OwnedUserId};
use matrix_sdk_ui::timeline::{
    EventTimelineItem, Timeline, TimelineDetails, TimelineItem, TimelineItemContent,
};
use tokio::sync::mpsc;

use crate::origin::{is_encrypted, sent_as};
use crate::timeline::{TimelineItem as PhotonItem, content_of, map_message};
use crate::{Decryption, ItemBody, ItemContent, ListDiff, QuotedEvent, ReplyQuote};

/// A reply, and the message it answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unfetched {
    reply: OwnedEventId,
    answers: OwnedEventId,
}

/// Which message `item` answers, when it is a reply to one nobody has asked for yet.
fn unfetched(item: &EventTimelineItem) -> Option<Unfetched> {
    let TimelineItemContent::MsgLike(message) = item.content() else {
        return None;
    };
    let quote = message.in_reply_to.as_ref()?;
    matches!(quote.event, TimelineDetails::Unavailable).then_some(())?;
    Some(Unfetched {
        reply: item.event_id()?.to_owned(),
        answers: quote.event_id.clone(),
    })
}

/// Ask for the message each of `items` answers, where it is not known yet.
pub fn request<'a>(
    items: impl IntoIterator<Item = &'a Arc<TimelineItem>>,
    quotes: &mpsc::UnboundedSender<Unfetched>,
) {
    let wanted = items
        .into_iter()
        .filter_map(|item| unfetched(item.as_event()?));
    for quote in wanted {
        // The fetch task only stops with the handle, which stops the timeline's pump too.
        if quotes.send(quote).is_err() {
            break;
        }
    }
}

/// Fetch what arrives on `quotes` into the timeline, one at a time, until the sender goes away.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
pub async fn fetch(mut quotes: mpsc::UnboundedReceiver<Unfetched>, origins: Origins) {
    while let Some(Unfetched { reply, answers }) = quotes.recv().await {
        if !origins.learn(answers).await {
            continue;
        }
        if let Err(error) = origins.timeline.fetch_details_for_event(&reply).await {
            tracing::debug!(%error, "the message a reply answers was not fetched");
        }
    }
}

/// A message that was fetched, as it can be told from another.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Fetched {
    sender: OwnedUserId,
    content: ItemContent,
    decryption: Decryption,
}

/// How the messages that replies answer were sent. The SDK shows what such a message says
/// without it.
#[derive(Clone)]
pub struct Origins {
    timeline: Arc<Timeline>,
    /// Those that were fetched, by event.
    fetched: Arc<Mutex<HashMap<OwnedEventId, Fetched>>>,
}

#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
impl Origins {
    pub fn new(timeline: Arc<Timeline>) -> Self {
        let fetched = Arc::default();
        Self { timeline, fetched }
    }

    pub fn room(&self) -> &Room {
        self.timeline.room()
    }

    fn fetched(&self) -> MutexGuard<'_, HashMap<OwnedEventId, Fetched>> {
        self.fetched.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Fetch `event` and remember how it was sent. Whether a reply may show it, which it may not
    /// when it cannot be read or is by someone the user ignores.
    async fn learn(&self, event: OwnedEventId) -> bool {
        let room = self.room();
        let found = match room.load_or_fetch_event(&event, None).await {
            Ok(found) => found,
            Err(error) => {
                tracing::debug!(%error, "the message a reply answers could not be read");
                return false;
            }
        };
        let Some(sender) = found.sender() else {
            return false;
        };
        if room.client().is_user_ignored(&sender).await {
            return false;
        }
        if let Some(content) = said(&found) {
            let decryption = sent_as(&found, is_encrypted(room).await);
            let fetched = Fetched { sender, content, decryption };
            self.fetched().insert(event, fetched);
        }
        true
    }

    /// Say in `diffs` how the message each reply answers was sent. In an encrypted room, one
    /// that nothing is known of is not shown.
    pub async fn tell(&self, diffs: &mut [ListDiff<PhotonItem>]) {
        let items = diffs.iter_mut().flat_map(ListDiff::values_mut);
        let answered: Vec<_> = items.filter_map(quote_in).collect();
        if answered.is_empty() || !is_encrypted(self.room()).await {
            return;
        }
        for quote in answered {
            let Some(quoted) = &mut quote.quoted else {
                continue;
            };
            // Not anyone's words: a deleted message, or one that cannot be read.
            if matches!(quoted.content, ItemContent::Unsupported { .. }) {
                continue;
            }
            match self.origin(&quote.event_id, quoted).await {
                Some(decryption) => quoted.decryption = decryption,
                None => quote.quoted = None,
            }
        }
    }

    /// How `quoted`, the message `event`, was sent.
    async fn origin(&self, event: &str, quoted: &QuotedEvent) -> Option<Decryption> {
        let event = EventId::parse(event).ok()?;
        if let Some(item) = self.timeline.item_by_event_id(&event).await {
            return Some(content_of(&item).1);
        }
        // The SDK fetched it once more, so the server could have answered with another.
        let fetched = self.fetched().get(&event).cloned()?;
        let same = fetched.sender == quoted.sender.user_id && fetched.content == quoted.content;
        same.then_some(fetched.decryption)
    }
}

/// The message `item` answers, where it is known what that says.
fn quote_in(item: &mut PhotonItem) -> Option<&mut ReplyQuote> {
    let ItemBody::Event(event) = &mut item.body else {
        return None;
    };
    event.in_reply_to.as_mut().filter(|quote| quote.quoted.is_some())
}

/// What `event` says, if it is a message.
fn said(event: &TimelineEvent) -> Option<ItemContent> {
    let AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::RoomMessage(message)) =
        event.raw().deserialize().ok()?
    else {
        return None;
    };
    Some(map_message(&message.as_original()?.content.msgtype))
}
