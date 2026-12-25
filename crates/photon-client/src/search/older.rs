//! Reading back further than the SDK does by itself, for who wants more history on this device.

use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;
use std::time::SystemTime;

use matrix_sdk::Room;
use matrix_sdk::deserialized_responses::TimelineEvent;
use matrix_sdk::event_cache::EventCache;
use matrix_sdk::event_cache::EventCacheError;
use matrix_sdk::ruma::MilliSecondsSinceUnixEpoch;
use matrix_sdk::ruma::RoomId;

use super::KeepBack;
use super::index::directory;
use crate::SignedIn;

/// Holds how far back was read; its age says how long ago.
const OLDER_MARKER: &str = "older-read";

/// How long older messages are not read again for. The SDK empties what it keeps now and then,
/// such as when someone is ignored, and only another look finds that.
const READ_EVERY: Duration = Duration::from_hours(7 * 24);

/// Between two requests to the server, so that they do not get in the way of anything else.
const PAUSE: Duration = Duration::from_secs(1);

/// The most one request asks for.
const PAGE: u16 = 100;

/// The most events read back in one room. All of them are in memory until the room is done.
const MOST_EVENTS: usize = 20_000;

/// How many times in a row a room may give nothing before it is left alone.
const MOST_EMPTY: u32 = 10;

/// Why a room is done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Done {
    FarEnough,
    Start,
    Most,
    NothingCame,
}

pub(super) fn marker(store: &Path) -> PathBuf {
    directory(store).join(OLDER_MARKER)
}

/// Read every joined room back as far as `keep` says, into what is kept on this device and the
/// search's index.
///
/// The newest three months are [`index_history`](super::index_history)'s, so this does nothing
/// when `keep` asks for no more, nor when as much was read in the last week. Rooms go one at a
/// time, the most recent first. A room that `is_open` is left out, as all that is read would
/// land in its timeline too; it comes last, if it was closed by then.
#[tracing::instrument(name = "search.read_older", skip_all, fields(session_id = %signed_in.session_id, ?keep))]
pub async fn read_older(
    signed_in: &SignedIn,
    store: &Path,
    keep: KeepBack,
    is_open: impl Fn(&RoomId) -> bool,
) {
    if keep == KeepBack::Quarter {
        return;
    }
    let marker = marker(store);
    if read_lately(&marker).is_some_and(|read| read >= keep) {
        tracing::debug!("older messages were read back this far not long ago");
        return;
    }
    let Some(events) = signed_in.client.event_cache() else {
        tracing::warn!("the client keeps no events, so older messages are not read");
        return;
    };
    let mut rooms = signed_in.client.joined_rooms();
    rooms.sort_by_key(|room| std::cmp::Reverse(room.recency_stamp()));
    let (later, now): (Vec<_>, Vec<_>) =
        rooms.into_iter().partition(|room| is_open(room.room_id()));
    let mut failed = 0_usize;
    let rooms = now.len().saturating_add(later.len());
    for room in now.into_iter().chain(later) {
        if is_open(room.room_id()) {
            tracing::debug!(room_id = %room.room_id(), "not read further back while it is open");
            continue;
        }
        match read_back(events, &room, keep).await {
            Ok(done) => tracing::debug!(room_id = %room.room_id(), ?done, "a room was read back"),
            Err(error) => {
                failed = failed.saturating_add(1);
                tracing::warn!(%error, room_id = %room.room_id(), "a room could not be read back");
            }
        }
    }
    tracing::info!(rooms, failed, "older messages were read");
    // Without the marker they are read again at the next start. A few rooms may refuse every
    // time; when most fail, it is more likely that the server is out of reach.
    if failed <= rooms / 2
        && let Err(error) = std::fs::create_dir_all(directory(store))
            .and_then(|()| std::fs::write(&marker, keep.name()))
    {
        tracing::warn!(%error, "could not note that older messages were read");
    }
}

/// How far back was read in the last [`READ_EVERY`].
fn read_lately(marker: &Path) -> Option<KeepBack> {
    let written = std::fs::metadata(marker).ok()?.modified().ok()?;
    let read = std::fs::read_to_string(marker).ok()?;
    (written.elapsed().ok()? < READ_EVERY)
        .then(|| KeepBack::ALL.into_iter().find(|keep| keep.name() == read))
        .flatten()
}

async fn read_back(
    events: &EventCache,
    room: &Room,
    keep: KeepBack,
) -> Result<Done, EventCacheError> {
    let (cache, _running) = events.room(room.room_id()).await?;
    // Held until the room is done; without a listener left the SDK lets go of what was read.
    let (_, _listening) = cache.subscribe().await?;
    let pages = cache.pagination();
    let mut read = 0_usize;
    let mut empty = 0_u32;
    loop {
        let page = pages.run_backwards_once(PAGE).await?;
        read = read.saturating_add(page.events.len());
        empty = if page.events.is_empty() {
            empty.saturating_add(1)
        } else {
            0
        };
        // Newest first, so the last one with a time is the oldest.
        let oldest = page.events.iter().rev().find_map(TimelineEvent::timestamp);
        let age = oldest
            .and_then(MilliSecondsSinceUnixEpoch::to_system_time)
            .and_then(|sent| SystemTime::now().duration_since(sent).ok());
        if page.reached_start {
            return Ok(Done::Start);
        }
        if keep
            .reach()
            .is_some_and(|reach| age.is_some_and(|age| age >= reach))
        {
            return Ok(Done::FarEnough);
        }
        if read >= MOST_EVENTS {
            return Ok(Done::Most);
        }
        if empty >= MOST_EMPTY {
            return Ok(Done::NothingCame);
        }
        if page.from_network || page.events.is_empty() {
            tokio::time::sleep(PAUSE).await;
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test that panics is a failing test")]
mod tests {
    use super::*;

    #[test]
    fn what_was_read_lately_is_known_by_its_name() {
        let kept = tempfile::tempdir().unwrap();
        let marker = kept.path().join(OLDER_MARKER);
        assert_eq!(read_lately(&marker), None);
        std::fs::write(&marker, KeepBack::Year.name()).unwrap();
        assert_eq!(read_lately(&marker), Some(KeepBack::Year));
        std::fs::write(&marker, "a century").unwrap();
        assert_eq!(read_lately(&marker), None);
    }

    #[test]
    fn what_was_read_long_ago_is_read_again() {
        let kept = tempfile::tempdir().unwrap();
        let marker = kept.path().join(OLDER_MARKER);
        std::fs::write(&marker, KeepBack::Everything.name()).unwrap();
        let file = std::fs::File::options().write(true).open(&marker).unwrap();
        let before = SystemTime::now()
            .checked_sub(READ_EVERY)
            .unwrap_or(SystemTime::UNIX_EPOCH);
        file.set_modified(before).unwrap();
        assert_eq!(read_lately(&marker), None);
    }
}
