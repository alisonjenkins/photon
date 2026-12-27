//! Fetch the key of each undecryptable message on screen from the server key backup.
//!
//! The client downloads the whole backup once, when the backup key first arrives
//! ([`crate::encryption_settings`]). That leaves gaps: a download that failed (an expired access
//! token, say) is never retried, keys the user's other devices back up afterwards are never
//! fetched, and a partial key (one that starts at a later message index) is never replaced. So
//! each open timeline asks the backup for the key of every undecryptable message it shows, once
//! per Megolm session while it is open. Opening the room again asks again, but not soon for a key
//! the backup did not have ([`MissedKeys`]). The SDK redecrypts the timeline when a fetched key is
//! imported.

use std::collections::HashMap;
use std::collections::HashSet;
use std::future::Future;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::time::Duration;

use matrix_sdk::ruma::time::Instant;
use matrix_sdk_ui::timeline::{EncryptedMessage, MsgLikeKind, TimelineItemContent};
use tokio::sync::mpsc;

/// The Megolm session whose key would open this item, when it is an undecryptable message.
#[must_use]
pub const fn missing_session_id(content: &TimelineItemContent) -> Option<&str> {
    match content {
        TimelineItemContent::MsgLike(msg) => match &msg.kind {
            MsgLikeKind::UnableToDecrypt(EncryptedMessage::MegolmV1AesSha2 {
                session_id, ..
            }) => Some(session_id.as_str()),
            _ => None,
        },
        _ => None,
    }
}

/// What one fetch from the backup did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fetched {
    /// The backup held the key and it was imported.
    Imported,
    /// Nothing to fetch with: this device has no backup key yet.
    NoBackupKey,
    /// The backup does not hold this key.
    NotInBackup,
    /// The request failed.
    Failed,
}

/// How long a key the backup did not have is not asked for again: this, then twice as long each
/// time it is still not there, up to [`LONGEST_WAIT`].
const FIRST_WAIT: Duration = Duration::from_mins(15);
const LONGEST_WAIT: Duration = Duration::from_hours(24);

/// A key the backup did not have when it was last asked.
#[derive(Debug, Clone, Copy)]
struct Missed {
    at: Instant,
    wait: Duration,
}

/// The keys the account's backup did not have, by Megolm session, over every timeline that is
/// opened. Clones share it.
#[derive(Debug, Clone, Default)]
pub struct MissedKeys(Arc<Mutex<HashMap<String, Missed>>>);

impl MissedKeys {
    fn missed(&self) -> MutexGuard<'_, HashMap<String, Missed>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether `session_id` is worth asking for at `now`.
    fn is_due(&self, session_id: &str, now: Instant) -> bool {
        let missed = self.missed().get(session_id).copied();
        missed.is_none_or(|missed| now.saturating_duration_since(missed.at) >= missed.wait)
    }

    /// Note what asking for `session_id` at `now` came to.
    fn note(&self, session_id: String, outcome: Fetched, now: Instant) {
        let mut missed = self.missed();
        match outcome {
            Fetched::Imported => {
                missed.remove(&session_id);
            }
            Fetched::NotInBackup => {
                let wait = missed.get(&session_id).map_or(FIRST_WAIT, |last| {
                    last.wait.saturating_mul(2).min(LONGEST_WAIT)
                });
                missed.insert(session_id, Missed { at: now, wait });
            }
            // Nobody looked for the key.
            Fetched::NoBackupKey | Fetched::Failed => {}
        }
    }
}

/// Sessions already asked for, so each is fetched once per timeline.
#[derive(Debug, Default)]
pub struct AskedSessions(HashSet<String>);

impl AskedSessions {
    /// The sessions among `ids` not asked for yet, each once, now marked as asked.
    pub fn take_new<'a>(&mut self, ids: impl IntoIterator<Item = &'a str>) -> Vec<String> {
        ids.into_iter()
            .filter(|id| self.0.insert((*id).to_owned()))
            .map(str::to_owned)
            .collect()
    }
}

/// Fetch each session id that arrives on `requests`, one at a time, until the sender goes away.
/// Those lately in `missed` are left out.
pub async fn fetch_sessions<F, Fut>(
    mut requests: mpsc::UnboundedReceiver<String>,
    missed: MissedKeys,
    fetch: F,
) where
    F: Fn(String) -> Fut,
    Fut: Future<Output = Fetched>,
{
    while let Some(session_id) = requests.recv().await {
        if !missed.is_due(&session_id, Instant::now()) {
            continue;
        }
        let outcome = fetch(session_id.clone()).await;
        tracing::info!(session_id = %session_id, ?outcome, "backup.fetch_room_key");
        missed.note(session_id, outcome, Instant::now());
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::arithmetic_side_effects, clippy::expect_used)]

    use matrix_sdk_base::crypto::types::events::UtdCause;
    use matrix_sdk_ui::timeline::MsgLikeContent;

    use super::*;

    fn utd(session_id: &str) -> TimelineItemContent {
        TimelineItemContent::MsgLike(MsgLikeContent::unable_to_decrypt(
            EncryptedMessage::MegolmV1AesSha2 {
                sender_key: None,
                device_id: None,
                session_id: session_id.into(),
                cause: UtdCause::Unknown,
            },
        ))
    }

    #[test]
    fn an_undecryptable_message_names_the_session_whose_key_opens_it() {
        assert_eq!(missing_session_id(&utd("SESSION_A")), Some("SESSION_A"));
    }

    #[test]
    fn an_item_that_is_not_an_undecryptable_message_needs_no_key() {
        assert_eq!(missing_session_id(&TimelineItemContent::CallInvite), None);
    }

    #[test]
    fn each_session_is_asked_for_once_however_many_messages_share_it() {
        let mut asked = AskedSessions::default();
        assert_eq!(
            asked.take_new(["A", "B", "A"]),
            vec!["A".to_owned(), "B".to_owned()]
        );
        assert!(asked.take_new(["B", "A"]).is_empty());
    }

    #[tokio::test]
    async fn every_requested_session_is_fetched_in_turn_whatever_the_last_one_did() {
        let (tx, rx) = mpsc::unbounded_channel();
        let fetched = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&fetched);
        for id in ["HIT", "MISS", "ERR"] {
            tx.send(id.to_owned()).expect("send");
        }
        drop(tx);

        fetch_sessions(rx, MissedKeys::default(), move |id: String| {
            log.lock().expect("lock").push(id.clone());
            async move {
                match id.as_str() {
                    "HIT" => Fetched::Imported,
                    "MISS" => Fetched::NoBackupKey,
                    _ => Fetched::Failed,
                }
            }
        })
        .await;

        assert_eq!(*fetched.lock().expect("lock"), ["HIT", "MISS", "ERR"]);
    }

    #[test]
    fn a_key_the_backup_lacks_is_asked_for_ever_more_rarely() {
        let missed = MissedKeys::default();
        let mut now = Instant::now();
        assert!(missed.is_due("A", now));
        for minutes in [15, 30, 60, 120, 240, 480, 960, 1440, 1440] {
            missed.note("A".to_owned(), Fetched::NotInBackup, now);
            let wait = Duration::from_mins(minutes);
            let just_before = wait.saturating_sub(Duration::from_secs(1));
            assert!(!missed.is_due("A", now + just_before), "{minutes}");
            assert!(missed.is_due("A", now + wait), "{minutes}");
            now += wait;
        }
        assert!(missed.is_due("B", now), "each key counts for itself");
        missed.note("A".to_owned(), Fetched::Imported, now);
        assert!(missed.is_due("A", now));
    }

    #[test]
    fn a_failed_request_does_not_put_off_the_next() {
        let missed = MissedKeys::default();
        let now = Instant::now();
        for outcome in [Fetched::Failed, Fetched::NoBackupKey] {
            missed.note("A".to_owned(), outcome, now);
            assert!(missed.is_due("A", now), "{outcome:?}");
        }
    }

    #[tokio::test]
    async fn another_timeline_does_not_ask_again_for_what_the_backup_lacks() {
        let missed = MissedKeys::default();
        let asked = Arc::new(Mutex::new(0));
        for _ in 0..3 {
            let (tx, rx) = mpsc::unbounded_channel();
            tx.send("A".to_owned()).expect("send");
            drop(tx);
            let count = Arc::clone(&asked);
            fetch_sessions(rx, missed.clone(), move |_| {
                *count.lock().expect("lock") += 1;
                async { Fetched::NotInBackup }
            })
            .await;
        }
        assert_eq!(*asked.lock().expect("lock"), 1);
    }
}
