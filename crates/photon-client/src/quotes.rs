//! Fetch the message each reply on screen answers, when the timeline does not hold it.
//!
//! The SDK finds the answered message among those it has loaded, and only there. For one from
//! further back, or one outside the open thread, it waits to be asked. What it then finds
//! arrives as a change of the reply.

use std::sync::Arc;

use matrix_sdk::ruma::{EventId, OwnedEventId};
use matrix_sdk_ui::timeline::{
    EventTimelineItem, Timeline, TimelineDetails, TimelineItem, TimelineItemContent,
};
use tokio::sync::mpsc;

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

/// Fetch what arrives on `quotes` into `timeline`, one at a time, until the sender goes away.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
pub async fn fetch(mut quotes: mpsc::UnboundedReceiver<Unfetched>, timeline: Arc<Timeline>) {
    while let Some(Unfetched { reply, answers }) = quotes.recv().await {
        if from_ignored(&timeline, &answers).await {
            continue;
        }
        if let Err(error) = timeline.fetch_details_for_event(&reply).await {
            tracing::debug!(%error, "the message a reply answers was not fetched");
        }
    }
}

/// Whether `event` is by someone the user ignores, whose words no reply may show.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn from_ignored(timeline: &Timeline, event: &EventId) -> bool {
    let room = timeline.room();
    // One that cannot be read shows nothing, and the timeline marks it so.
    let Ok(event) = room.load_or_fetch_event(event, None).await else {
        return false;
    };
    match event.sender() {
        Some(sender) => room.client().is_user_ignored(&sender).await,
        None => true,
    }
}
