//! The threads of a room, the one with the newest reply first, and whether each has replies
//! not read yet.

use futures_util::future::join_all;
use matrix_sdk::Room;
use matrix_sdk::deserialized_responses::TimelineEvent;
use matrix_sdk::room::ListThreadsOptions;
use matrix_sdk::ruma::EventId;
use matrix_sdk::ruma::MilliSecondsSinceUnixEpoch;
use matrix_sdk::ruma::RoomId;
use matrix_sdk::ruma::api::client::threads::get_threads::v1::IncludeThreads;
use matrix_sdk::ruma::events::receipt::ReceiptThread;
use matrix_sdk::ruma::events::receipt::ReceiptType;
use matrix_sdk::ruma::uint;
use matrix_sdk_ui::timeline::TimelineItemContent;
use serde::Deserialize;

use crate::Decryption;
use crate::ItemContent;
use crate::Sender;
use crate::SignedIn;
use crate::map_content;
use crate::origin::is_encrypted;
use crate::origin::sent_as;

/// One page of a room's threads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ThreadsPage {
    pub threads: Vec<RoomThread>,
    /// What the next page is asked for with; `None` after the last.
    pub next: Option<String>,
}

/// One thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomThread {
    /// The event id of the message it starts from.
    pub root_id: String,
    pub root: ThreadMessage,
    /// The newest reply; `None` when it cannot be read.
    pub latest: Option<ThreadMessage>,
    pub replies: u32,
    /// This account took part, and somebody answered since it last read the thread.
    pub unread: bool,
}

/// A message of a thread, as far as a list shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadMessage {
    pub sender: Sender,
    pub content: ItemContent,
    pub decryption: Decryption,
    pub sent_ms: u64,
}

/// Why a room's threads were not read.
#[derive(Debug, thiserror::Error)]
pub enum ThreadsError {
    #[error("{room_id} is not a room this account knows")]
    UnknownRoom { room_id: String },
    #[error("the homeserver did not list the threads")]
    List(#[source] matrix_sdk::Error),
}

/// A page of the threads of `room_id`, or with `mine` of those this account took part in,
/// from `from` on.
///
/// # Errors
/// [`ThreadsError::UnknownRoom`] for a room this account does not know; [`ThreadsError::List`]
/// when the homeserver does not answer.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.threads", skip_all, fields(session_id = %signed_in.session_id, room_id, mine))]
pub async fn threads(
    signed_in: &SignedIn,
    room_id: &str,
    mine: bool,
    from: Option<String>,
) -> Result<ThreadsPage, ThreadsError> {
    let room = RoomId::parse(room_id)
        .ok()
        .and_then(|id| signed_in.client.get_room(&id))
        .ok_or_else(|| ThreadsError::UnknownRoom {
            room_id: room_id.to_owned(),
        })?;
    let listed = room
        .list_threads(ListThreadsOptions {
            include_threads: if mine {
                IncludeThreads::Participated
            } else {
                IncludeThreads::All
            },
            from,
            limit: Some(uint!(20)),
        })
        .await
        .map_err(ThreadsError::List)?;
    let encrypted = is_encrypted(&room).await;
    let threads = listed
        .chunk
        .into_iter()
        .map(|root| thread(&room, encrypted, root));
    let threads: Vec<_> = join_all(threads).await.into_iter().flatten().collect();
    tracing::debug!(threads = threads.len(), "threads listed");
    Ok(ThreadsPage {
        threads,
        next: listed.prev_batch_token,
    })
}

async fn thread(room: &Room, encrypted: bool, first: TimelineEvent) -> Option<RoomThread> {
    let root_id = first.event_id()?.to_owned();
    let (summary, latest) = first.thread_summary_with_latest_event()?;
    let mine = first.sender().is_some_and(|sender| sender == room.own_user_id());
    let took_part = mine || took_part(&first);
    let newest = Newest {
        own: latest
            .sender()
            .is_some_and(|sender| sender == room.own_user_id()),
        id: latest.event_id().map(ToString::to_string),
        at: latest.timestamp(),
    };
    let read = if took_part && !newest.own {
        last_read(room, &root_id).await
    } else {
        Vec::new()
    };
    Some(RoomThread {
        root_id: root_id.to_string(),
        root: message(room, encrypted, first).await?,
        latest: message(room, encrypted, latest).await,
        replies: summary.num_replies,
        unread: took_part && newest.is_unread(&read),
    })
}

/// The newest reply of a thread.
pub struct Newest {
    pub own: bool,
    pub id: Option<String>,
    pub at: Option<MilliSecondsSinceUnixEpoch>,
}

impl Newest {
    /// Whether none of `read`, each the message read up to and when, covers it.
    pub fn is_unread(&self, read: &[(String, Option<MilliSecondsSinceUnixEpoch>)]) -> bool {
        let covers = |(event, at): &(String, Option<MilliSecondsSinceUnixEpoch>)| {
            self.id.as_ref() == Some(event) || (at.is_some() && *at >= self.at)
        };
        !self.own && !read.iter().any(covers)
    }
}

/// Where this account read the thread of `thread_root` up to, by its public and its private receipt.
pub async fn last_read(
    room: &Room,
    thread_root: &EventId,
) -> Vec<(String, Option<MilliSecondsSinceUnixEpoch>)> {
    let mut read = Vec::new();
    for kind in [ReceiptType::Read, ReceiptType::ReadPrivate] {
        for thread in [
            ReceiptThread::Thread(thread_root.to_owned()),
            ReceiptThread::Unthreaded,
        ] {
            let found = room
                .load_user_receipt(kind.clone(), &thread, room.own_user_id())
                .await;
            match found {
                Ok(found) => {
                    read.extend(found.map(|(event, receipt)| (event.to_string(), receipt.ts)));
                }
                Err(error) => tracing::debug!(%error, "a thread's receipt could not be read"),
            }
        }
    }
    read
}

async fn message(
    room: &Room,
    encrypted: bool,
    event: TimelineEvent,
) -> Option<ThreadMessage> {
    let user = event.sender()?;
    let sent_ms = event.timestamp()?.get().into();
    let sent = sent_as(&event, encrypted);
    let content = TimelineItemContent::from_event(room, event).await?;
    let (content, unread) = map_content(&content, None);
    let decryption = if matches!(unread, Decryption::UnableToDecrypt { .. }) {
        unread
    } else {
        sent
    };
    let member = room.get_member_no_sync(&user).await.ok().flatten();
    Some(ThreadMessage {
        sender: Sender {
            user_id: user.to_string(),
            display_name: member
                .as_ref()
                .and_then(|member| member.display_name())
                .map(ToOwned::to_owned),
            avatar: None,
        },
        content,
        decryption,
        sent_ms,
    })
}

/// Whether the homeserver says that this account answered in the thread of `root`.
pub fn took_part(root: &TimelineEvent) -> bool {
    #[derive(Deserialize)]
    struct Unsigned {
        #[serde(rename = "m.relations")]
        relations: Option<Relations>,
    }
    #[derive(Deserialize)]
    struct Relations {
        #[serde(rename = "m.thread")]
        thread: Option<Thread>,
    }
    #[derive(Deserialize)]
    struct Thread {
        #[serde(default)]
        current_user_participated: bool,
    }
    root.raw()
        .get_field::<Unsigned>("unsigned")
        .ok()
        .flatten()
        .and_then(|unsigned| unsigned.relations?.thread)
        .is_some_and(|thread| thread.current_user_participated)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(ms: u32) -> MilliSecondsSinceUnixEpoch {
        MilliSecondsSinceUnixEpoch(ms.into())
    }

    fn newest(own: bool) -> Newest {
        Newest {
            own,
            id: Some("$newest".to_owned()),
            at: Some(at(100)),
        }
    }

    #[test]
    fn a_thread_is_unread_until_a_receipt_reaches_its_newest_reply() {
        let read = |event: &str, ts| [(event.to_owned(), ts)];
        assert!(newest(false).is_unread(&[]));
        assert!(newest(false).is_unread(&read("$older", Some(at(50)))));
        assert!(newest(false).is_unread(&read("$older", None)));
        assert!(!newest(false).is_unread(&read("$newest", None)));
        assert!(!newest(false).is_unread(&read("$older", Some(at(100)))));
        assert!(!newest(true).is_unread(&[]), "one's own reply is unread");
    }
}
