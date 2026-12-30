//! What is new for an account that is signed in on this device and not in use.
//!
//! Nothing of such an account is shown, so its room list is not read. [`AccountNewsWatch`]
//! hears the messages and invites the account's push rules notify about, and the calls that ask
//! for the account, and passes on that there is one, in which room, and what a message says when it
//! can be read as it comes.

use std::collections::HashSet;
use std::sync::Mutex;
use std::sync::PoisonError;

use futures_channel::mpsc::UnboundedReceiver;
use futures_channel::mpsc::unbounded;
use matrix_sdk::deserialized_responses::RawAnySyncOrStrippedTimelineEvent;
use matrix_sdk::ruma::MilliSecondsSinceUnixEpoch;
use matrix_sdk::ruma::push::Action;
use matrix_sdk::sync::Notification;
use photon_platform::ui_wake;
use serde_json::Value;

use crate::call_alerts::CallAlert;
use crate::call_alerts::CallAlerts;
use crate::notified::MESSAGE_TYPES;
use crate::notified::NoticeSaid;
use crate::notified::said;

/// What kind of thing is new.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewsKind {
    Message,
    Mention,
    Invite,
    /// Someone started a call; `ring` when it would ring in the account in use.
    Call { ring: bool },
}

/// Something new for an account that is not in use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountNews {
    pub room_id: String,
    pub room_name: String,
    pub kind: NewsKind,
    /// How long ago it was sent, as the homeserver dates it. An invite has no date.
    pub age_ms: Option<u64>,
    /// Who wrote a message, and what; `None` when it could not be read.
    pub said: Option<NoticeSaid>,
}

/// The [`AccountNews`] of one account. Drop it to stop listening.
#[derive(Debug)]
pub struct AccountNewsWatch {
    news: UnboundedReceiver<AccountNews>,
    calls: CallAlerts,
}

impl AccountNewsWatch {
    /// Listen to every room of `client`. Start it before the account syncs.
    pub async fn start(client: &matrix_sdk::Client) -> Self {
        let calls = CallAlerts::start(client);
        let (sender, news) = unbounded();
        // The homeserver sends an open invite again each time sync starts afresh.
        let invited = client.invited_rooms().into_iter();
        let invited: HashSet<_> = invited.map(|room| room.room_id().to_owned()).collect();
        let invited = Mutex::new(invited);
        client
            .register_notification_handler(move |notification, room, _| {
                // The client keeps its handlers for good; this one is idle once the watch is gone.
                let new = if sender.is_closed() {
                    None
                } else {
                    read(&notification).filter(|(kind, _)| {
                        *kind != NewsKind::Invite
                            || invited
                                .lock()
                                .unwrap_or_else(PoisonError::into_inner)
                                .insert(room.room_id().to_owned())
                    })
                };
                let sender = sender.clone();
                async move {
                    let Some((kind, age_ms)) = new else {
                        return;
                    };
                    let id = room.room_id().to_string();
                    let name = room.cached_display_name();
                    let news = AccountNews {
                        room_name: name.map_or_else(|| id.clone(), |name| name.to_string()),
                        room_id: id,
                        kind,
                        age_ms,
                        said: match &notification.event {
                            RawAnySyncOrStrippedTimelineEvent::Sync(event) => {
                                said(event, &room).await
                            }
                            RawAnySyncOrStrippedTimelineEvent::Stripped(_) => None,
                        },
                    };
                    if sender.unbounded_send(news).is_ok() {
                        ui_wake::request();
                    }
                }
            })
            .await;
        Self { news, calls }
    }

    /// The next one, or `None` when nothing is waiting. Never blocks.
    pub fn try_next(&mut self) -> Option<AccountNews> {
        if let Ok(news) = self.news.try_recv() {
            return Some(news);
        }
        // A call of the past and an answer to one are for the account's own list of calls.
        while let Some(alert) = self.calls.try_next() {
            if let CallAlert::Started(call) = alert {
                let kind = NewsKind::Call { ring: call.rings() };
                return Some(AccountNews {
                    room_id: call.room_id,
                    room_name: call.room_name,
                    kind,
                    age_ms: Some(0),
                    said: None,
                });
            }
        }
        None
    }
}

/// What `notification` is about, and how old that is; `None` when it is no message or invite.
fn read(notification: &Notification) -> Option<(NewsKind, Option<u64>)> {
    let event = match &notification.event {
        RawAnySyncOrStrippedTimelineEvent::Sync(event) => event,
        RawAnySyncOrStrippedTimelineEvent::Stripped(_) => return Some((NewsKind::Invite, None)),
    };
    let event = event.deserialize_as_unchecked::<Value>().ok()?;
    if !MESSAGE_TYPES.contains(&event.get("type")?.as_str()?) {
        return None;
    }
    let kind = if notification.actions.iter().any(Action::is_highlight) {
        NewsKind::Mention
    } else {
        NewsKind::Message
    };
    let now: u64 = MilliSecondsSinceUnixEpoch::now().get().into();
    let sent = event.get("origin_server_ts").and_then(Value::as_u64);
    Some((kind, sent.map(|sent| now.saturating_sub(sent))))
}
